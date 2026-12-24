//! What is true as a scene begins. One rule decides it, for every reader.
use std::collections::HashMap;

use eidetic_core::contracts::{
    ChangeEventId, StoryFactKind, StoryFactSource, StoryFactStance, StoryFactStatus,
};
use rusqlite::{Connection, OptionalExtension, Row, named_params, types::Type};
use serde::Serialize;

use super::names::plain;
use super::order::StoryOrder;
use crate::history_store::HistoryStoreError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Named {
    pub node_id: String,
    pub name: String,
}

/// A stored fact. Scene fields are the numbers behind `S12`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Fact {
    pub number: u32,
    pub event_id: ChangeEventId,
    pub subject: Named,
    pub kind: StoryFactKind,
    pub object: Option<Named>,
    pub value: Option<String>,
    pub negated: bool,
    pub holder: Option<Named>,
    pub stance: Option<StoryFactStance>,
    pub from_scene: Option<u32>,
    pub from_order: u32,
    pub until_scene: Option<u32>,
    pub stated_scene: Option<u32>,
    pub source: StoryFactSource,
    pub status: StoryFactStatus,
    pub disputes: Option<u32>,
    #[serde(skip)]
    pub(crate) id: String,
    #[serde(skip)]
    pub(crate) address: String,
    #[serde(skip)]
    pub(crate) run_id: Option<String>,
}

impl Fact {
    /// What it says, apart from when: used to tell a restatement from a change.
    pub(crate) fn same_as(&self, other: &Fact) -> bool {
        self.subject.node_id == other.subject.node_id
            && self.negated == other.negated
            && value_key(
                self.object.as_ref().map(|o| o.node_id.as_str()),
                self.value.as_deref(),
            ) == value_key(
                other.object.as_ref().map(|o| o.node_id.as_str()),
                other.value.as_deref(),
            )
    }

    /// Everyone and everything the fact names.
    pub(crate) fn named(&self) -> impl Iterator<Item = &Named> {
        std::iter::once(&self.subject)
            .chain(&self.object)
            .chain(&self.holder)
    }

    pub(crate) fn held_object(&self) -> Option<&str> {
        (self.kind == StoryFactKind::Holds && self.holder.is_none())
            .then_some(self.object.as_ref())
            .flatten()
            .map(|object| object.node_id.as_str())
    }
}

fn value_key(object: Option<&str>, value: Option<&str>) -> (String, String) {
    (
        object.unwrap_or_default().to_owned(),
        value.map(plain).unwrap_or_default(),
    )
}

pub(crate) struct AddressParts<'a> {
    pub fact_id: &'a str,
    pub subject: &'a str,
    pub kind: StoryFactKind,
    pub object: Option<&'a str>,
    pub value: Option<&'a str>,
    pub negated: bool,
    pub holder: Option<&'a str>,
    pub stance: Option<StoryFactStance>,
}

/// Facts with one address replace each other over time. A bible object has one
/// holder at a time, so everyone's hold on it shares an address.
pub(crate) fn address(parts: &AddressParts<'_>) -> String {
    let AddressParts {
        fact_id,
        subject,
        kind,
        object,
        value,
        ..
    } = parts;
    let key = match (kind, object) {
        (StoryFactKind::Event, _) => format!("event|{fact_id}"),
        (StoryFactKind::Holds, Some(object)) if parts.negated => {
            format!("{object}|held|not|{subject}")
        }
        (StoryFactKind::Holds, Some(object)) => format!("{object}|held"),
        (kind, _) if kind.holds_one_value() => format!("{subject}|{}", kind.as_str()),
        (kind, object) => format!(
            "{subject}|{}|{}|{}",
            kind.as_str(),
            object.unwrap_or_default(),
            value.map(plain).unwrap_or_default()
        ),
    };
    match (parts.holder, parts.stance) {
        (Some(holder), Some(stance)) => format!("{holder}|{}>{key}", stance.as_str()),
        _ => key,
    }
}

/// The address whose fact this one can also end: a hold and "does not hold".
pub(crate) fn opposite_address(parts: &AddressParts<'_>) -> Option<String> {
    (parts.kind == StoryFactKind::Holds && parts.object.is_some()).then(|| {
        address(&AddressParts {
            negated: !parts.negated,
            fact_id: parts.fact_id,
            subject: parts.subject,
            kind: parts.kind,
            object: parts.object,
            value: parts.value,
            holder: parts.holder,
            stance: parts.stance,
        })
    })
}

/// Which facts to read. Every form is answered from an index.
pub(crate) enum Select<'a> {
    /// Facts naming any of these bible entries.
    About(&'a [String]),
    Addresses(&'a [String]),
    /// Facts whose own words contain this text. Used only to explain a name
    /// that is not in the bible, and scans fact values.
    Saying(&'a str),
}

impl Select<'_> {
    fn sql(&self) -> &'static str {
        match self {
            Self::About(_) => {
                "SELECT address FROM story_facts WHERE status = 'current'
                   AND subject_node_id IN (SELECT value FROM json_each(:which))
                 UNION SELECT address FROM story_facts WHERE status = 'current'
                   AND object_node_id IN (SELECT value FROM json_each(:which))
                 UNION SELECT address FROM story_facts WHERE status = 'current'
                   AND holder_node_id IN (SELECT value FROM json_each(:which))"
            }
            Self::Addresses(_) => "SELECT value AS address FROM json_each(:which)",
            Self::Saying(_) => {
                "SELECT address FROM story_facts WHERE status = 'current'
                   AND instr(lower(value_text), lower(:which)) > 0"
            }
        }
    }

    fn parameter(&self) -> Result<String, HistoryStoreError> {
        Ok(match self {
            Self::About(items) | Self::Addresses(items) => serde_json::to_string(items)?,
            Self::Saying(text) => (*text).to_owned(),
        })
    }

    fn covers(&self, fact: &Fact) -> bool {
        match self {
            Self::About(ids) => fact.named().any(|named| ids.contains(&named.node_id)),
            Self::Addresses(_) | Self::Saying(_) => true,
        }
    }
}

const COLUMNS: &str = "f.number, f.id, f.updated_event_id, f.subject_node_id, sn.name, f.kind,
    f.object_node_id, o.name, f.value_text, f.negated, f.holder_node_id, h.name, f.stance,
    f.from_scene, f.from_order, f.until_scene, f.stated_scene, f.source, f.status, f.disputes,
    f.address, f.run_id";

// Facts about a deleted bible entry are dropped before anything is chosen, so a
// deleted holder does not hide the one before.
const NAMES: &str = "CROSS JOIN bible_graph_nodes sn
        ON sn.id = f.subject_node_id AND sn.deleted_event_id IS NULL
    LEFT JOIN bible_graph_nodes o ON o.id = f.object_node_id
    LEFT JOIN bible_graph_nodes h ON h.id = f.holder_node_id";
const NAMES_LIVE: &str = "o.deleted_event_id IS NULL AND h.deleted_event_id IS NULL";

// `:ranks ->> n` is scene n's place in the story, or null for a deleted scene.
// Joining a table of ranks instead made SQLite scan all scenes for every fact.
const STARTED: &str = "(f.from_scene IS NULL OR :ranks ->> f.from_scene < :at)";
/// What the AI said goes with the scene that said it; the writer's word stays.
const STILL_SAID: &str = "(f.source = 'writer' OR f.stated_scene IS NULL
    OR :ranks ->> f.stated_scene IS NOT NULL)";

/// Facts true when `at` scenes have already happened, one per address.
///
/// The rule: the writer's latest fact that still holds wins, unless it is not
/// `firm` and an AI or imported one starts in a later scene. Without a writer's
/// fact the latest start wins. The winner is dropped if it has stopped, and never
/// replaced by an older fact. Events are not state and are left out.
pub(crate) fn current(
    conn: &Connection,
    order: &StoryOrder,
    at: usize,
    select: &Select<'_>,
) -> Result<Vec<Fact>, HistoryStoreError> {
    let facts = query(conn, &current_sql(select), order, at, select)?;
    let mut facts = settle_holds(facts, order);
    facts.retain(|fact| select.covers(fact));
    Ok(facts)
}

fn query(
    conn: &Connection,
    sql: &str,
    order: &StoryOrder,
    at: usize,
    select: &Select<'_>,
) -> Result<Vec<Fact>, HistoryStoreError> {
    Ok(conn
        .prepare_cached(sql)?
        .query_map(
            named_params! {
                ":ranks": order.ranks_json(), ":at": at as i64, ":which": select.parameter()?
            },
            row_to_fact,
        )?
        .collect::<Result<Vec<_>, _>>()?)
}

/// A writer's fact only the writer can move on from. The rest, such as where
/// someone is, may change in a later scene unless the writer said until when.
pub(super) fn firm(fact: &Fact) -> bool {
    fact.source == StoryFactSource::Writer && (fact.until_scene.is_some() || !fact.kind.moves_on())
}

/// Which of two facts that still hold is true. `current_sql` states the same rule.
fn beats(one: &Fact, other: &Fact, order: &StoryOrder) -> bool {
    let start = |fact: &Fact| start_rank(fact, order);
    let writers = |fact: &Fact| fact.source == StoryFactSource::Writer;
    match (writers(one), writers(other)) {
        (true, false) => firm(one) || start(one) >= start(other),
        (false, true) => !firm(other) && start(one) > start(other),
        _ => {
            (start(one), one.from_order, one.number)
                > (start(other), other.from_order, other.number)
        }
    }
}

fn current_sql(select: &Select<'_>) -> String {
    let moves_on = StoryFactKind::ALL
        .iter()
        .filter(|kind| kind.moves_on())
        .map(|kind| format!("'{}'", kind.as_str()))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "WITH touched AS MATERIALIZED ({touched}), started AS (
            SELECT f.number, f.address, f.source = 'writer' AS by_writer, f.from_order,
                f.until_scene IS NOT NULL OR f.kind NOT IN ({moves_on}) AS firm,
                COALESCE(:ranks ->> f.from_scene, -1) AS start, :ranks ->> f.until_scene AS stop
            FROM touched t
            CROSS JOIN story_facts f ON f.address = t.address AND f.status = 'current'
            {NAMES}
            WHERE {NAMES_LIVE} AND f.kind <> 'event' AND {STARTED} AND {STILL_SAID}
        ), judged AS (
            SELECT *, COALESCE(stop < :at AND stop >= start, 0) AS stopped FROM started
        ), led AS (
            SELECT *, FIRST_VALUE(by_writer AND NOT stopped AND NOT firm) OVER lead AS may_move_on,
                FIRST_VALUE(start) OVER lead AS lead_start
            FROM judged WINDOW lead AS (
                PARTITION BY address
                ORDER BY by_writer AND NOT stopped DESC, start DESC, from_order DESC, number DESC)
        ), chosen AS (
            SELECT number, stopped, row_number() OVER (
                PARTITION BY address
                ORDER BY NOT by_writer AND may_move_on AND start > lead_start DESC,
                    by_writer AND NOT stopped DESC, start DESC, from_order DESC, number DESC
            ) AS pick FROM led
        )
        SELECT {COLUMNS} FROM chosen c CROSS JOIN story_facts f ON f.number = c.number {NAMES}
        WHERE c.pick = 1 AND NOT c.stopped
        ORDER BY f.number",
        touched = select.sql()
    )
}

/// A hold and a "does not hold" by the same person live at two addresses, and
/// an object someone holds is no longer where it was last put.
fn settle_holds(facts: Vec<Fact>, order: &StoryOrder) -> Vec<Fact> {
    let holds: HashMap<&str, Vec<&Fact>> = facts.iter().fold(HashMap::new(), |mut map, fact| {
        if let Some(object) = fact.held_object() {
            map.entry(object).or_default().push(fact);
        }
        map
    });
    let beaten = |fact: &Fact| {
        if let Some(object) = fact.held_object() {
            return holds[object].iter().any(|other| {
                other.negated != fact.negated
                    && other.subject.node_id == fact.subject.node_id
                    && beats(other, fact, order)
            });
        }
        fact.kind == StoryFactKind::Location
            && fact.holder.is_none()
            && holds
                .get(fact.subject.node_id.as_str())
                .is_some_and(|holds| {
                    holds.iter().any(|hold| {
                        !hold.negated
                            && beats(hold, fact, order)
                            && start_rank(hold, order) > start_rank(fact, order)
                    })
                })
    };
    let keep: Vec<bool> = facts.iter().map(|fact| !beaten(fact)).collect();
    drop(holds);
    facts
        .into_iter()
        .zip(keep)
        .filter_map(|(fact, keep)| keep.then_some(fact))
        .collect()
}

pub(super) fn start_rank(fact: &Fact, order: &StoryOrder) -> Option<usize> {
    fact.from_scene.and_then(|scene| order.rank(scene))
}

/// Facts that start in scene `at` or later, the nearest at each address.
/// These are never current: callers show them apart from what is.
pub(crate) fn later(
    conn: &Connection,
    order: &StoryOrder,
    at: usize,
    select: &Select<'_>,
) -> Result<Vec<Fact>, HistoryStoreError> {
    let mut facts = query(conn, &later_sql(select), order, at, select)?;
    facts.retain(|fact| select.covers(fact));
    Ok(facts)
}

fn later_sql(select: &Select<'_>) -> String {
    format!(
        "WITH touched AS MATERIALIZED ({touched}), chosen AS (
            SELECT f.number, :ranks ->> f.from_scene AS start, row_number() OVER (
                PARTITION BY f.address
                ORDER BY :ranks ->> f.from_scene, f.source = 'writer' DESC, f.from_order DESC, f.number DESC
            ) AS pick
            FROM touched t
            CROSS JOIN story_facts f ON f.address = t.address AND f.status = 'current'
            WHERE :ranks ->> f.from_scene >= :at AND {STILL_SAID}
        )
        SELECT {COLUMNS} FROM chosen c CROSS JOIN story_facts f ON f.number = c.number {NAMES}
        WHERE c.pick = 1 AND {NAMES_LIVE}
        ORDER BY c.start, f.from_order, f.number",
        touched = select.sql()
    )
}

/// Events already past when `at` scenes have happened, latest first.
pub(crate) fn past_events(
    conn: &Connection,
    order: &StoryOrder,
    at: usize,
    about: &[String],
) -> Result<Vec<Fact>, HistoryStoreError> {
    query(conn, &past_events_sql(), order, at, &Select::About(about))
}

fn past_events_sql() -> String {
    format!(
        "WITH touched AS MATERIALIZED ({touched})
        SELECT {COLUMNS} FROM touched t
        CROSS JOIN story_facts f ON f.address = t.address AND f.status = 'current'
        {NAMES}
        WHERE {NAMES_LIVE} AND f.kind = 'event' AND {STARTED} AND {STILL_SAID}
        ORDER BY COALESCE(:ranks ->> f.from_scene, -1) DESC, f.from_order DESC, f.number DESC",
        touched = Select::About(&[]).sql()
    )
}

/// The reads that must stay on indexes.
#[cfg(test)]
pub(super) fn queries() -> Vec<String> {
    let selects = [Select::About(&[]), Select::Addresses(&[])];
    selects
        .iter()
        .flat_map(|select| [current_sql(select), later_sql(select)])
        .chain([past_events_sql()])
        .collect()
}

/// Current facts that start in one scene, in the order given.
pub(crate) fn starting_in(conn: &Connection, scene: u32) -> Result<Vec<Fact>, HistoryStoreError> {
    list(
        conn,
        "f.from_scene = ?1 AND f.status = 'current' ORDER BY f.from_order, f.number",
        scene,
    )
}

pub(crate) fn questions(conn: &Connection) -> Result<Vec<Fact>, HistoryStoreError> {
    list(
        conn,
        "f.status = 'question' AND f.number > ?1 ORDER BY f.number",
        0,
    )
}

/// The AI's facts, true or undecided, that a scene's or beat's saved text states.
pub(crate) fn stated_by(conn: &Connection, node_id: &str) -> Result<Vec<Fact>, HistoryStoreError> {
    let sql = format!(
        "SELECT {COLUMNS} FROM story_fact_statements t
         JOIN story_facts f ON f.number = t.fact {NAMES}
         WHERE t.node_id = ?1 AND f.source = 'ai' AND f.status <> 'retired'
         ORDER BY f.number"
    );
    let mut statement = conn.prepare_cached(&sql)?;
    Ok(statement
        .query_map([node_id], row_to_fact)?
        .collect::<Result<Vec<_>, _>>()?)
}

/// Every current or named fact at an address, for comparing whole histories.
pub(crate) fn history_at(
    conn: &Connection,
    fact: &Fact,
    also: &[u32],
) -> Result<Vec<Fact>, HistoryStoreError> {
    // Both sides of a hold: "x|held" and "x|held|not|...".
    let base = fact
        .address
        .split("|held|not|")
        .next()
        .unwrap_or(&fact.address);
    let sql = format!(
        "SELECT {COLUMNS} FROM story_facts f {NAMES}
         WHERE {NAMES_LIVE} AND (f.status = 'current' OR f.number IN (SELECT value FROM json_each(:also)))
           AND (f.address = :base OR (f.address >= :base || '|not|' AND f.address < :base || '|not}}'))
         ORDER BY f.number"
    );
    let mut statement = conn.prepare_cached(&sql)?;
    Ok(statement
        .query_map(
            named_params! { ":base": base, ":also": serde_json::to_string(also)? },
            row_to_fact,
        )?
        .collect::<Result<Vec<_>, _>>()?)
}

pub(crate) fn by_number(conn: &Connection, number: u32) -> Result<Option<Fact>, HistoryStoreError> {
    let sql = format!("SELECT {COLUMNS} FROM story_facts f {NAMES} WHERE f.number = ?1");
    Ok(conn
        .prepare_cached(&sql)?
        .query_row([number], row_to_fact)
        .optional()?)
}

pub(crate) fn list(
    conn: &Connection,
    condition: &str,
    parameter: u32,
) -> Result<Vec<Fact>, HistoryStoreError> {
    let sql =
        format!("SELECT {COLUMNS} FROM story_facts f {NAMES} WHERE {NAMES_LIVE} AND {condition}");
    let mut statement = conn.prepare_cached(&sql)?;
    Ok(statement
        .query_map([parameter], row_to_fact)?
        .collect::<Result<Vec<_>, _>>()?)
}

/// The rule in `current`, over facts already in hand at one address.
pub(crate) fn winner<'a>(facts: &[&'a Fact], order: &StoryOrder, at: usize) -> Option<&'a Fact> {
    let stopped = |fact: &Fact| {
        fact.until_scene
            .and_then(|scene| order.rank(scene))
            .is_some_and(|until| {
                until < at && start_rank(fact, order).is_none_or(|start| until >= start)
            })
    };
    let begun: Vec<&Fact> = facts
        .iter()
        .copied()
        .filter(|fact| match fact.from_scene {
            None => true,
            Some(scene) => order.rank(scene).is_some_and(|rank| rank < at),
        })
        .filter(|fact| {
            fact.source == StoryFactSource::Writer
                || fact
                    .stated_scene
                    .is_none_or(|scene| order.rank(scene).is_some())
        })
        .collect();
    let latest = |among: &dyn Fn(&Fact) -> bool| {
        begun
            .iter()
            .copied()
            .filter(|fact| among(fact))
            .max_by_key(|fact| (start_rank(fact, order), fact.from_order, fact.number))
    };
    let writers = |fact: &Fact| fact.source == StoryFactSource::Writer;
    let best = match latest(&|fact| writers(fact) && !stopped(fact)) {
        None => latest(&|_| true),
        Some(last_word) => latest(&|fact| !writers(fact))
            .filter(|other| beats(other, last_word, order))
            .or(Some(last_word)),
    };
    best.filter(|fact| !stopped(fact))
}

pub(crate) fn row_to_fact(row: &Row<'_>) -> rusqlite::Result<Fact> {
    fn known<T>(row: &Row<'_>, index: usize, parse: fn(&str) -> Option<T>) -> rusqlite::Result<T> {
        let text: String = row.get(index)?;
        parse(&text).ok_or_else(|| {
            rusqlite::Error::FromSqlConversionFailure(
                index,
                Type::Text,
                format!("unknown story fact value {text}").into(),
            )
        })
    }
    let named = |id: usize| -> rusqlite::Result<Option<Named>> {
        Ok(match (row.get(id)?, row.get(id + 1)?) {
            (Some(node_id), Some(name)) => Some(Named { node_id, name }),
            _ => None,
        })
    };
    let event: String = row.get(2)?;
    Ok(Fact {
        number: row.get(0)?,
        id: row.get(1)?,
        event_id: ChangeEventId(uuid::Uuid::parse_str(&event).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(2, Type::Text, Box::new(error))
        })?),
        subject: Named {
            node_id: row.get(3)?,
            name: row.get(4)?,
        },
        kind: known(row, 5, StoryFactKind::parse)?,
        object: named(6)?,
        value: row.get(8)?,
        negated: row.get(9)?,
        holder: named(10)?,
        stance: match row.get::<_, Option<String>>(12)? {
            Some(_) => Some(known(row, 12, StoryFactStance::parse)?),
            None => None,
        },
        from_scene: row.get(13)?,
        from_order: row.get(14)?,
        until_scene: row.get(15)?,
        stated_scene: row.get(16)?,
        source: known(row, 17, StoryFactSource::parse)?,
        status: known(row, 18, StoryFactStatus::parse)?,
        disputes: row.get(19)?,
        address: row.get(20)?,
        run_id: row.get(21)?,
    })
}
