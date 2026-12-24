//! Reads by name and scene. Each answer comes from one database snapshot.
use std::collections::{HashMap, HashSet};

use eidetic_core::contracts::{StoryFactKind, StoryFactSource, StoryFactStatus};
use rusqlite::{Connection, named_params};

use super::facts::{self, Fact, Select};
use super::names::{Cast, Entry, Lookup, plain};
use super::order::{Scene, StoryOrder};
use super::render::{clip, fact_line, statement};
use crate::history_store::HistoryStoreError;

/// Most facts one look_up lists before it counts the rest.
pub(crate) const LOOK_UP_FACTS: usize = 12;
const LATER_FACTS: usize = 4;
const FOUND_PASSAGES: usize = 5;
const PASSAGE_CHARS: usize = 240;
/// Most scene text one read_scene returns, about 2,000 tokens.
const SCENE_CHARS: usize = 8_000;
const AFFECTED_SCENES: usize = 12;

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

pub(crate) struct ScriptLine {
    pub block_id: String,
    pub number: usize,
    pub kind: String,
    pub text: String,
    pub by_writer: bool,
    /// Who speaks, on dialogue.
    pub speaker: Option<String>,
}

impl ScriptLine {
    pub fn display(&self) -> String {
        let text = self.text.trim();
        match (&self.speaker, self.kind.as_str()) {
            (Some(speaker), "dialogue") => format!("{speaker}: {text}"),
            (_, "note") => format!("[note] {text}"),
            _ => text.to_owned(),
        }
    }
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

    // ── look_up ────────────────────────────────────────────────────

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

    // ── script ─────────────────────────────────────────────────────

    /// The saved lines of some scenes, their beats included, in script order.
    pub fn lines(&self, scenes: &[u32]) -> Result<HashMap<u32, Vec<ScriptLine>>, ReadError> {
        let mut statement = self.conn.prepare_cached(
            "WITH source AS MATERIALIZED (
                SELECT s.number, n.id FROM story_scenes s JOIN nodes n ON n.id = s.node_id
                WHERE s.number IN (SELECT value FROM json_each(:scenes))
                UNION ALL
                SELECT s.number, beat.id FROM story_scenes s
                JOIN nodes beat ON beat.parent_id = s.node_id AND beat.level = 'Beat'
                WHERE s.number IN (SELECT value FROM json_each(:scenes))
             )
             SELECT source.number, b.id, b.block_kind, b.text, EXISTS (
                SELECT 1 FROM script_spans sp WHERE sp.block_id = b.id
                  AND sp.deleted_event_id IS NULL AND sp.provenance = 'user_edited')
             FROM source
             JOIN script_segments g ON g.source_node_id = source.id
                AND g.document_id = 'script.document.main' AND g.deleted_event_id IS NULL
             JOIN script_blocks b ON b.segment_id = g.id AND b.deleted_event_id IS NULL
             ORDER BY source.number, g.start_ms, g.sort_order, g.id, b.sort_order, b.id",
        )?;
        let mut rows =
            statement.query(named_params! { ":scenes": serde_json::to_string(scenes)? })?;
        let mut lines: HashMap<u32, Vec<ScriptLine>> = HashMap::new();
        while let Some(row) = rows.next()? {
            let scene = lines.entry(row.get(0)?).or_default();
            let kind: String = row.get(2)?;
            let speaker = match kind.as_str() {
                "dialogue" | "parenthetical" => scene.last().and_then(|last| {
                    if last.kind == "character" {
                        Some(last.text.trim().to_owned())
                    } else {
                        last.speaker.clone()
                    }
                }),
                _ => None,
            };
            scene.push(ScriptLine {
                block_id: row.get(1)?,
                number: scene.len() + 1,
                kind,
                text: row.get(3)?,
                by_writer: row.get(4)?,
                speaker,
            });
        }
        Ok(lines)
    }

    pub fn read_scene(&self, scene: &str, from_line: usize) -> Result<Answer, ReadError> {
        let scene = self.scene(scene)?;
        let lines = self.lines(&[scene.number])?.remove(&scene.number);
        let place = self.rank(scene) + 1;
        let mut text = format!(
            "{}, {place} of {} in story order.\n",
            scene.label(),
            self.order.scenes.len()
        );
        let Some(lines) = lines else {
            text.push_str("Nothing is written in this scene yet.");
            return Ok(Answer {
                text,
                ..Answer::default()
            });
        };
        if from_line > lines.len() {
            return wrong(format!(
                "{} has {} lines. Send from_line between 1 and {}, or leave it out.",
                scene.handle(),
                lines.len(),
                lines.len()
            ));
        }
        let start = text.chars().count();
        for line in &lines[from_line.max(1) - 1..] {
            let shown = format!(
                "{} {}{}\n",
                line.number,
                if line.by_writer { "[writer] " } else { "" },
                line.display()
            );
            let used = text.chars().count() - start;
            if used > 0 && used + shown.chars().count() > SCENE_CHARS {
                text.push_str(&format!(
                    "and {} more lines. Send from_line {} to continue.\n",
                    lines.len() + 1 - line.number,
                    line.number
                ));
                break;
            }
            text.push_str(&shown);
        }
        Ok(Answer {
            text: text.trim_end().to_owned(),
            ..Answer::default()
        })
    }

    pub fn find_in_script(
        &self,
        words: &str,
        scene: &str,
        include_later: bool,
    ) -> Result<Answer, ReadError> {
        let scene = self.scene(scene)?;
        let at = self.rank(scene);
        let terms: Vec<String> = plain(words)
            .split(' ')
            .filter(|word| !word.is_empty())
            .take(12)
            .map(|word| format!("\"{word}\""))
            .collect();
        if terms.is_empty() {
            return wrong("Send words as one or more words that appear in the script.");
        }
        let until = if include_later {
            self.order.scenes.len()
        } else {
            at + 1
        };
        // All the words in one line first; any of them when none has them all.
        let mut found = self.search(&terms.join(" "), until)?;
        let mut loose = false;
        if found.is_empty() && terms.len() > 1 {
            found = self.search(&terms.join(" OR "), until)?;
            loose = true;
        }
        let shown = clip(words, 60);
        let Some(total) = found.first().map(|found| found.total) else {
            let hint = if include_later {
                "Try fewer or different words."
            } else {
                "Only scenes up to this one were searched. Try other words, or include_later true."
            };
            return Ok(Answer {
                text: format!("No line has \"{shown}\". {hint}"),
                ..Answer::default()
            });
        };
        let scenes: Vec<u32> = found.iter().map(|found| found.scene).collect();
        let lines = self.lines(&scenes)?;
        let mut text = if loose {
            format!("No line has all of \"{shown}\". Closest:\n")
        } else {
            String::new()
        };
        for hit in &found {
            let line = lines
                .get(&hit.scene)
                .and_then(|lines| lines.iter().find(|line| line.block_id == hit.block_id));
            let (Some(line), Some(place)) = (line, self.order.get(hit.scene)) else {
                continue;
            };
            let later = if self.rank(place) > at {
                format!(" (later than S{}, not known yet)", scene.number)
            } else {
                String::new()
            };
            text.push_str(&format!(
                "{} line {}{later}: {}\n",
                place.label(),
                line.number,
                clip(&line.display(), PASSAGE_CHARS)
            ));
        }
        if total > found.len() {
            text.push_str(&format!(
                "and {} more lines. Add words to narrow this.\n",
                total - found.len()
            ));
        }
        Ok(Answer {
            text: text.trim_end().to_owned(),
            ..Answer::default()
        })
    }

    fn search(&self, query: &str, until: usize) -> Result<Vec<Hit>, ReadError> {
        let mut statement = self.conn.prepare_cached(
            "WITH hit AS MATERIALIZED (
                SELECT rowid AS row, bm25(story_script_fts) AS score
                FROM story_script_fts WHERE story_script_fts MATCH :query
             )
             SELECT s.number, b.id, count(*) OVER ()
             FROM hit JOIN story_script_rows r ON r.row = hit.row
             JOIN script_blocks b ON b.id = r.block_id AND b.deleted_event_id IS NULL
             JOIN script_segments g ON g.id = b.segment_id AND g.deleted_event_id IS NULL
                AND g.document_id = 'script.document.main'
             JOIN nodes n ON n.id = g.source_node_id
             JOIN story_scenes s
                ON s.node_id = CASE n.level WHEN 'Beat' THEN n.parent_id ELSE n.id END
             WHERE :ranks ->> s.number < :until
             ORDER BY hit.score, :ranks ->> s.number DESC, b.sort_order
             LIMIT :limit",
        )?;
        Ok(statement
            .query_map(
                named_params! {
                    ":ranks": self.order.ranks_json(), ":query": query,
                    ":until": until as i64, ":limit": FOUND_PASSAGES as i64
                },
                |row| {
                    Ok(Hit {
                        scene: row.get(0)?,
                        block_id: row.get(1)?,
                        total: row.get::<_, i64>(2)? as usize,
                    })
                },
            )?
            .collect::<Result<Vec<_>, _>>()?)
    }

    // ── scenes_affected ────────────────────────────────────────────

    pub fn fact(&self, given: &str) -> Result<Fact, ReadError> {
        let number = given
            .trim()
            .trim_start_matches(['F', 'f'])
            .split_whitespace()
            .next()
            .and_then(|number| number.parse::<u32>().ok());
        let Some(number) = number else {
            return wrong(format!(
                "\"{}\" is not a fact handle. Send one like \"F31\", as shown by look_up.",
                clip(given, 40)
            ));
        };
        match facts::by_number(self.conn, number)? {
            Some(fact) => Ok(fact),
            None => wrong(format!(
                "There is no fact F{number}. Call look_up to see fact handles."
            )),
        }
    }

    /// Scenes a fact changes: where the value entering the scene differs with
    /// and without it, among scenes written from it or naming what it is about.
    pub fn affected(&self, fact: &Fact) -> Result<Vec<Affected>, ReadError> {
        let replaced: Option<u32> = self.conn.query_row(
            "SELECT replaces FROM story_facts WHERE number = ?1",
            [fact.number],
            |row| row.get(0),
        )?;
        let also: Vec<u32> = std::iter::once(fact.number).chain(replaced).collect();
        let mut history = facts::history_at(self.conn, fact, &also)?;
        for item in &mut history {
            // A question is judged as if the writer had said yes.
            if item.number == fact.number && item.status == StoryFactStatus::Question {
                item.source = StoryFactSource::Writer;
            }
        }
        let retired = fact.status == StoryFactStatus::Retired;
        let with: Vec<&Fact> = history
            .iter()
            .filter(|item| Some(item.number) != replaced)
            .collect();
        let without: Vec<&Fact> = history
            .iter()
            .filter(|item| item.number != fact.number)
            .collect();
        let mut changed: HashMap<u32, (Option<Fact>, Option<Fact>)> = HashMap::new();
        for (at, scene) in self.order.scenes.iter().enumerate() {
            let before = facts::winner(&without, &self.order, at);
            let after = facts::winner(&with, &self.order, at);
            let same = match (before, after) {
                (Some(before), Some(after)) => before.same_as(after),
                (None, None) => true,
                _ => false,
            };
            if !same {
                let (before, after) = (before.cloned(), after.cloned());
                changed.insert(
                    scene.number,
                    if retired {
                        (after, before)
                    } else {
                        (before, after)
                    },
                );
            }
        }
        if changed.is_empty() {
            return Ok(Vec::new());
        }
        let links = self.scenes_linked_to(fact)?;
        Ok(self
            .order
            .scenes
            .iter()
            .filter_map(|scene| {
                let why = links.get(&scene.number)?;
                let (old, new) = changed.remove(&scene.number)?;
                Some(Affected {
                    scene: scene.label(),
                    scene_number: scene.number,
                    old,
                    new,
                    why: why.clone(),
                })
            })
            .collect())
    }

    /// Scenes given a fact at this address, and scenes whose lines name what it
    /// is about, with the reason in words.
    fn scenes_linked_to(&self, fact: &Fact) -> Result<HashMap<u32, String>, ReadError> {
        let mut links = HashMap::new();
        for named in fact.named() {
            let terms: Vec<String> = self
                .cast
                .search_names_of(&named.node_id)
                .iter()
                .map(|name| format!("\"{name}\""))
                .collect();
            if terms.is_empty() {
                continue;
            }
            let mut statement = self.conn.prepare_cached(
                "SELECT DISTINCT s.number FROM story_script_fts
                 JOIN story_script_rows r ON r.row = story_script_fts.rowid
                 JOIN script_blocks b ON b.id = r.block_id AND b.deleted_event_id IS NULL
                 JOIN script_segments g ON g.id = b.segment_id AND g.deleted_event_id IS NULL
                 JOIN nodes n ON n.id = g.source_node_id
                 JOIN story_scenes s
                    ON s.node_id = CASE n.level WHEN 'Beat' THEN n.parent_id ELSE n.id END
                 WHERE story_script_fts MATCH ?1",
            )?;
            for scene in statement.query_map([terms.join(" OR ")], |row| row.get(0))? {
                links
                    .entry(scene?)
                    .or_insert_with(|| format!("names {}", named.name));
            }
        }
        let mut statement = self.conn.prepare_cached(
            "SELECT DISTINCT r.scene FROM story_facts f
             JOIN story_scene_receipts r ON r.fact = f.number WHERE f.address = ?1",
        )?;
        for scene in statement.query_map([&fact.address], |row| row.get(0))? {
            links.insert(scene?, "was written from it".to_owned());
        }
        Ok(links)
    }

    pub fn scenes_affected(&self, given: &str) -> Result<Answer, ReadError> {
        let fact = self.fact(given)?;
        let affected = self.affected(&fact)?;
        let line = fact_line(&fact);
        let status = match fact.status {
            StoryFactStatus::Current => "",
            StoryFactStatus::Question => " It is waiting for the writer; if accepted:",
            StoryFactStatus::Retired => " It is retired:",
        };
        if affected.is_empty() {
            return Ok(Answer {
                text: format!("{line}.{status} no written scene needs a second look."),
                ..Answer::default()
            });
        }
        let mut text = format!("{line}.{status} {} scene(s) to check:\n", affected.len());
        let say = |fact: &Option<Fact>| {
            fact.as_ref()
                .map_or_else(|| "nothing recorded".to_owned(), statement)
        };
        for item in affected.iter().take(AFFECTED_SCENES) {
            text.push_str(&format!(
                "{} ({}): was {}; now {}\n",
                item.scene,
                item.why,
                say(&item.old),
                say(&item.new)
            ));
        }
        if affected.len() > AFFECTED_SCENES {
            text.push_str(&format!(
                "and {} more scenes\n",
                affected.len() - AFFECTED_SCENES
            ));
        }
        Ok(Answer {
            text: text.trim_end().to_owned(),
            ..Answer::default()
        })
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Affected {
    pub scene: String,
    pub scene_number: u32,
    pub old: Option<Fact>,
    pub new: Option<Fact>,
    pub why: String,
}

struct Hit {
    scene: u32,
    block_id: String,
    total: usize,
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
