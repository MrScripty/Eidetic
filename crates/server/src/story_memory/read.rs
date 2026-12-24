//! Reads by name and scene. Each answer comes from one database snapshot.
use std::collections::{HashMap, HashSet};

use eidetic_core::contracts::StoryFactKind;
use rusqlite::{Connection, named_params};

use super::facts::{self, Fact, Select};
use super::names::{Cast, Entry, Lookup, plain};
use super::order::{Scene, StoryOrder};
use super::render::{clip, fact_line};
use crate::history_store::HistoryStoreError;

/// Most facts one look_up lists before it counts the rest.
pub(crate) const LOOK_UP_FACTS: usize = 12;
const LATER_FACTS: usize = 4;

/// Either the request was wrong, and `Caller` says how to fix it, or storage failed.
#[derive(Debug)]
pub(crate) enum ReadError {
    Caller(String),
    Store(HistoryStoreError),
}

impl From<HistoryStoreError> for ReadError {
    fn from(error: HistoryStoreError) -> Self {
        Self::Store(error)
    }
}

impl From<rusqlite::Error> for ReadError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Store(error.into())
    }
}

impl From<serde_json::Error> for ReadError {
    fn from(error: serde_json::Error) -> Self {
        Self::Store(error.into())
    }
}

pub(crate) fn wrong<T>(message: impl Into<String>) -> Result<T, ReadError> {
    Err(ReadError::Caller(message.into()))
}

#[derive(Debug, Default)]
pub(crate) struct Answer {
    pub text: String,
    /// Facts shown as true, for the receipt of a scene written from them.
    pub given: Vec<u32>,
    /// Bible entries the answer covers, for telling later writes from stale ones.
    pub entries: Vec<String>,
}

/// One snapshot of the story: its scenes in order and everyone in the bible.
pub(crate) struct Memory<'c> {
    pub conn: &'c Connection,
    pub order: StoryOrder,
    pub cast: Cast,
}

impl<'c> Memory<'c> {
    /// The caller owns the read transaction.
    pub fn load(conn: &'c Connection) -> Result<Self, HistoryStoreError> {
        Ok(Self {
            conn,
            order: StoryOrder::load(conn)?,
            cast: Cast::load(conn)?,
        })
    }

    /// `S12`, `s12`, `12`, `S12 The Pier` or the title alone.
    pub fn scene(&self, given: &str) -> Result<&Scene, ReadError> {
        let given = given.trim();
        let handle = given
            .split([' ', ':', '"'])
            .next()
            .unwrap_or_default()
            .trim_start_matches(['S', 's']);
        if let Ok(number) = handle.parse::<u32>() {
            if let Some(scene) = self.order.get(number) {
                return Ok(scene);
            }
        }
        let title = plain(given);
        let titled: Vec<&Scene> = self
            .order
            .scenes
            .iter()
            .filter(|scene| !title.is_empty() && plain(&scene.title) == title)
            .collect();
        match titled.as_slice() {
            [only] => Ok(only),
            [] if self.order.scenes.is_empty() => {
                wrong("This story has no scenes yet, so there is nothing to read.")
            }
            [] => {
                let example = &self.order.scenes[0];
                let mut numbers: Vec<u32> =
                    self.order.scenes.iter().map(|scene| scene.number).collect();
                numbers.sort_unstable();
                wrong(format!(
                    "There is no scene \"{}\". Send scene as a handle like \"{}\" or an exact title. This story has {} scenes: {}.",
                    clip(given, 60),
                    example.handle(),
                    numbers.len(),
                    ranges(&numbers)
                ))
            }
            several => wrong(format!(
                "{} scenes are called \"{}\": {}. Send the handle.",
                several.len(),
                clip(given, 60),
                several
                    .iter()
                    .map(|scene| scene.handle())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        }
    }

    pub fn entry(&self, name: &str, forgiving: bool) -> Result<&Entry, ReadError> {
        let shown = clip(name, 60);
        match self.cast.find(name, forgiving) {
            Lookup::Found(entry) => Ok(entry),
            Lookup::Several(entries) => wrong(format!(
                "\"{shown}\" could be {}. Send one of these.",
                name_list(&entries)
            )),
            Lookup::Missing(close) if close.is_empty() => wrong(format!(
                "\"{shown}\" is not in the story bible. Use the name of a bible entry."
            )),
            Lookup::Missing(close) => wrong(format!(
                "\"{shown}\" is not in the story bible. Did you mean {}? If so, send that name.",
                name_list(&close)
            )),
        }
    }

    pub fn rank(&self, scene: &Scene) -> usize {
        self.order.rank(scene.number).unwrap_or_default()
    }

    pub fn look_up(
        &self,
        about: &[String],
        scene: &str,
        kind: Option<StoryFactKind>,
    ) -> Result<Answer, ReadError> {
        let scene = self.scene(scene)?;
        let at = self.rank(scene);
        let mut entries: Vec<&Entry> = Vec::new();
        for name in about {
            match self.entry(name, true) {
                Ok(entry) if !entries.contains(&entry) => entries.push(entry),
                Ok(_) => {}
                Err(ReadError::Caller(problem)) => {
                    return wrong(problem + &self.facts_saying(name, at)?);
                }
                Err(error) => return Err(error),
            }
        }
        let ids: Vec<String> = entries.iter().map(|entry| entry.id.clone()).collect();
        let names = entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let wanted = |fact: &Fact| kind.is_none_or(|kind| fact.kind == kind);

        let mut current = facts::current(self.conn, &self.order, at, &Select::About(&ids))?;
        let wrong_beliefs = self.wrong_beliefs(&current, at)?;
        let settled = settled_at(&current);
        current.retain(wanted);
        self.sort_for(&mut current, &ids);
        let events = facts::past_events(self.conn, &self.order, at, &ids)?;
        if kind == Some(StoryFactKind::Event) {
            current = events;
        }

        let mut text = String::new();
        let mut given = Vec::new();
        if current.is_empty() {
            let of_kind = kind.map_or(String::new(), |kind| format!(" of kind {}", kind.as_str()));
            text.push_str(&format!(
                "Nothing is recorded{of_kind} about {names} as {} begins.\n",
                scene.label()
            ));
        } else {
            text.push_str(&format!("True as {} begins:\n", scene.label()));
            for fact in current.iter().take(LOOK_UP_FACTS) {
                given.push(fact.number);
                text.push_str(&fact_line(fact));
                if let Some(truth) = wrong_beliefs.get(&fact.number) {
                    text.push_str(&format!(" - wrong, see F{truth}"));
                }
                text.push('\n');
            }
            if current.len() > LOOK_UP_FACTS {
                text.push_str(&format!(
                    "and {} more. {}\n",
                    current.len() - LOOK_UP_FACTS,
                    if kind.is_none() {
                        "Send kind to narrow this."
                    } else {
                        "Ask about fewer names to narrow this."
                    }
                ));
            }
        }
        if kind.is_none() {
            let past = facts::past_events(self.conn, &self.order, at, &ids)?.len();
            if past > 0 {
                text.push_str(&format!(
                    "{past} earlier event(s) not listed. Send kind \"event\" to see them.\n"
                ));
            }
            let bible = self.bible_lines(&ids, 3)?;
            if !bible.is_empty() {
                text.push_str("From the bible:\n");
                for line in bible {
                    text.push_str(&line);
                    text.push('\n');
                }
            }
        }
        let mut later = facts::later(self.conn, &self.order, at, &Select::About(&ids))?;
        later.retain(wanted);
        let during: Vec<&Fact> = later
            .iter()
            .filter(|fact| fact.from_scene == Some(scene.number))
            .collect();
        if !during.is_empty() {
            text.push_str(&format!("Set during S{}:\n", scene.number));
            for fact in during.iter().take(LATER_FACTS) {
                text.push_str(&fact_line(fact));
                text.push('\n');
            }
            if during.len() > LATER_FACTS {
                text.push_str(&format!("and {} more\n", during.len() - LATER_FACTS));
            }
        }
        self.push_later(&mut text, later, &settled, scene, LATER_FACTS);
        Ok(Answer {
            text: text.trim_end().to_owned(),
            given,
            entries: ids,
        })
    }

    /// For a name the bible lacks: facts that mention it in their own words.
    fn facts_saying(&self, name: &str, at: usize) -> Result<String, ReadError> {
        let name = plain(name);
        if name.chars().count() < 3 {
            return Ok(String::new());
        }
        let found = facts::current(self.conn, &self.order, at, &Select::Saying(&name))?;
        if found.is_empty() {
            return Ok(String::new());
        }
        Ok(format!(
            " These facts mention it: {}.",
            found
                .iter()
                .take(3)
                .map(fact_line)
                .collect::<Vec<_>>()
                .join("; ")
        ))
    }

    /// Facts linking the most of the names asked about first, then what is so
    /// before what is not, then by kind, then the newest.
    pub fn sort_for(&self, facts: &mut [Fact], ids: &[String]) {
        facts.sort_by_cached_key(|fact| {
            let linked: HashSet<&str> = fact
                .named()
                .map(|named| named.node_id.as_str())
                .filter(|id| ids.iter().any(|wanted| wanted == id))
                .collect();
            (
                std::cmp::Reverse(linked.len()),
                fact.negated,
                fact.holder.is_some(),
                StoryFactKind::ALL
                    .iter()
                    .position(|kind| *kind == fact.kind),
                std::cmp::Reverse(fact.from_scene.and_then(|scene| self.order.rank(scene))),
                std::cmp::Reverse(fact.number),
            )
        });
    }

    /// Beliefs and claims that the facts contradict, with the fact that does.
    pub fn wrong_beliefs(&self, facts: &[Fact], at: usize) -> Result<HashMap<u32, u32>, ReadError> {
        let held: Vec<(&Fact, String)> = facts
            .iter()
            .filter(|fact| fact.holder.is_some())
            .filter_map(|fact| {
                let (_, about) = fact.address.split_once('>')?;
                Some((fact, about.to_owned()))
            })
            .collect();
        if held.is_empty() {
            return Ok(HashMap::new());
        }
        let addresses: Vec<String> = held.iter().map(|(_, address)| address.clone()).collect();
        let truths: HashMap<String, Fact> =
            facts::current(self.conn, &self.order, at, &Select::Addresses(&addresses))?
                .into_iter()
                .map(|fact| (fact.address.clone(), fact))
                .collect();
        Ok(held
            .into_iter()
            .filter_map(|(belief, about)| {
                let truth = truths.get(&about)?;
                (!truth.same_as(belief)).then_some((belief.number, truth.number))
            })
            .collect())
    }

    /// Later facts go under their own heading, never among what is true now.
    pub fn push_later(
        &self,
        text: &mut String,
        later: Vec<Fact>,
        settled: &HashSet<String>,
        scene: &Scene,
        limit: usize,
    ) {
        let lines = self.later_lines(later, settled, scene.number, limit);
        if lines.is_empty() {
            return;
        }
        text.push_str(&later_heading(scene));
        text.push('\n');
        for line in lines {
            text.push_str(&line);
            text.push('\n');
        }
    }

    /// Prefer what this scene could contradict without knowing it: things no
    /// earlier scene has settled, then lasting ones, then the nearest. What only
    /// happens later comes last.
    pub fn later_lines(
        &self,
        mut later: Vec<Fact>,
        settled: &HashSet<String>,
        scene: u32,
        limit: usize,
    ) -> Vec<String> {
        later.retain(|fact| fact.from_scene != Some(scene));
        later.sort_by_cached_key(|fact| {
            (
                fact.kind == StoryFactKind::Event,
                settled.contains(&fact.address),
                matches!(fact.kind, StoryFactKind::Location | StoryFactKind::Holds),
                fact.from_scene.and_then(|scene| self.order.rank(scene)),
                fact.number,
            )
        });
        let mut lines: Vec<String> = later.iter().take(limit).map(fact_line).collect();
        if later.len() > limit {
            lines.push(format!("and {} more later", later.len() - limit));
        }
        lines
    }

    /// Baseline bible fields and untimed relationships, in plain words.
    pub fn bible_lines(&self, ids: &[String], per_entry: usize) -> Result<Vec<String>, ReadError> {
        let ids = serde_json::to_string(ids)?;
        let mut statement = self.conn.prepare_cached(
            "SELECT name, part_key, field_key, value, varies FROM (
                SELECT n.id AS node_id, n.name, p.part_key, f.field_key,
                    COALESCE(f.text_value, f.integer_value, f.number_value,
                        CASE f.bool_value WHEN 1 THEN 'yes' WHEN 0 THEN 'no' END) AS value,
                    EXISTS (SELECT 1 FROM bible_graph_snapshots s
                        JOIN bible_graph_snapshot_fields sf ON sf.snapshot_id = s.id
                        WHERE s.node_id = n.id AND s.deleted_event_id IS NULL
                          AND sf.deleted_event_id IS NULL
                          AND sf.part_key = p.part_key AND sf.field_key = f.field_key) AS varies,
                    row_number() OVER (PARTITION BY n.id ORDER BY p.sort_order, f.sort_order, f.id)
                        AS place
                FROM bible_graph_nodes n
                JOIN bible_graph_parts p ON p.node_id = n.id AND p.deleted_event_id IS NULL
                JOIN bible_graph_fields f ON f.part_id = p.id AND f.deleted_event_id IS NULL
                WHERE n.id IN (SELECT value FROM json_each(:ids)) AND n.deleted_event_id IS NULL
                  AND COALESCE(f.text_value, f.integer_value, f.number_value, f.bool_value, '') <> ''
             ) WHERE place <= :limit ORDER BY node_id, place",
        )?;
        let mut lines = statement
            .query_map(
                named_params! { ":ids": ids, ":limit": per_entry as i64 },
                |row| {
                    let value: rusqlite::types::Value = row.get(3)?;
                    let value = match value {
                        rusqlite::types::Value::Integer(value) => value.to_string(),
                        rusqlite::types::Value::Real(value) => value.to_string(),
                        rusqlite::types::Value::Text(value) => value,
                        _ => String::new(),
                    };
                    let varies: bool = row.get(4)?;
                    Ok(format!(
                        "{}, {}: {}{}",
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(2)?.replace('_', " "),
                        clip(&value, 160),
                        if varies {
                            " (starting value; it changes at a time not tied to a scene)"
                        } else {
                            ""
                        }
                    ))
                },
            )?
            .collect::<Result<Vec<_>, _>>()?;
        let mut statement = self.conn.prepare_cached(
            "SELECT DISTINCT a.name, e.label, b.name FROM bible_graph_edges e
             JOIN bible_graph_nodes a ON a.id = e.from_node_id AND a.deleted_event_id IS NULL
             JOIN bible_graph_nodes b ON b.id = e.to_node_id AND b.deleted_event_id IS NULL
             WHERE e.deleted_event_id IS NULL AND a.system_owned = 0 AND b.system_owned = 0
               AND e.id IN (
                 SELECT id FROM bible_graph_edges WHERE from_node_id IN (SELECT value FROM json_each(:ids))
                 UNION
                 SELECT id FROM bible_graph_edges WHERE to_node_id IN (SELECT value FROM json_each(:ids)))
             ORDER BY e.sort_order, a.name, b.name LIMIT 6",
        )?;
        let edges = statement
            .query_map(named_params! { ":ids": ids }, |row| {
                Ok(format!(
                    "{} - {} - {} (no dates given)",
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        lines.extend(edges);
        Ok(lines)
    }
}

pub(crate) fn settled_at(facts: &[Fact]) -> HashSet<String> {
    facts.iter().map(|fact| fact.address.clone()).collect()
}

pub(crate) fn later_heading(scene: &Scene) -> String {
    format!(
        "Settled later, not true yet in S{} (don't contradict, don't reveal):",
        scene.number
    )
}

pub(crate) fn name_list(entries: &[&Entry]) -> String {
    entries
        .iter()
        .take(5)
        .map(|entry| format!("{} ({})", entry.shown, entry.schema))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `S1 to S40, S43`
fn ranges(numbers: &[u32]) -> String {
    let mut parts: Vec<(u32, u32)> = Vec::new();
    for number in numbers {
        match parts.last_mut() {
            Some((_, end)) if *end + 1 == *number => *end = *number,
            _ => parts.push((*number, *number)),
        }
    }
    let shown = parts.len().min(8);
    let mut text = parts[..shown]
        .iter()
        .map(|(start, end)| {
            if start == end {
                format!("S{start}")
            } else {
                format!("S{start} to S{end}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    if parts.len() > shown {
        text.push_str(" and others");
    }
    text
}
