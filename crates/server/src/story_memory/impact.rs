//! Which written scenes no longer fit what the story holds true.
//!
//! A scene is measured from the change that saved its text: against the facts
//! its receipt says it was given, the facts its own text states, and later
//! facts about whoever it names.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use eidetic_core::contracts::*;
use rusqlite::{Connection, OptionalExtension};

use super::facts::{self, Fact, Select};
use super::read::{Memory, ReadError};
use super::review::says;
use crate::history_store::HistoryStoreError;

struct Known {
    fact: Fact,
    replaced_by: Option<u32>,
    /// Place of its latest change in the project's history.
    changed: i64,
}

/// A cause, and a key that stays the same while the cause does.
pub(crate) type KeyedCause = (String, StoryImpactCause);

/// The whole of story memory, read once for all scenes of a script.
pub(crate) struct StoryImpacts<'c> {
    memory: Memory<'c>,
    facts: BTreeMap<u32, Known>,
}

impl<'c> StoryImpacts<'c> {
    /// Absent for a project that has no story facts.
    pub fn load(conn: &'c Connection) -> Result<Option<Self>, HistoryStoreError> {
        if !super::schema::exists(conn)? {
            return Ok(None);
        }
        let all = facts::list(conn, "f.number > ?1 ORDER BY f.number", 0)?;
        if all.is_empty() {
            return Ok(None);
        }
        let changed: HashMap<u32, i64> = conn
            .prepare_cached(
                "SELECT f.number, e.rowid FROM story_facts f
                 JOIN change_events e ON e.id = f.updated_event_id",
            )?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let replaced: HashMap<u32, u32> = conn
            .prepare_cached("SELECT replaces, number FROM story_facts WHERE replaces IS NOT NULL")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(Some(Self {
            memory: Memory::load(conn)?,
            facts: all
                .into_iter()
                .map(|fact| {
                    let number = fact.number;
                    let known = Known {
                        changed: changed.get(&number).copied().unwrap_or_default(),
                        replaced_by: replaced.get(&number).copied(),
                        fact,
                    };
                    (number, known)
                })
                .collect(),
        }))
    }

    /// What changed for a scene's or beat's text since the change that saved it.
    pub fn since(
        &self,
        node_id: &str,
        generation: ChangeEventId,
        text: &str,
    ) -> Result<Vec<KeyedCause>, HistoryStoreError> {
        let conn = self.memory.conn;
        let written: Option<i64> = conn
            .prepare_cached("SELECT rowid FROM change_events WHERE id = ?1")?
            .query_row([generation.0.to_string()], |row| row.get(0))
            .optional()?;
        let Some(written) = written else {
            return Ok(Vec::new());
        };
        let changed: Vec<&Known> = self
            .facts
            .values()
            .filter(|known| known.changed > written)
            .collect();
        if changed.is_empty() {
            return Ok(Vec::new());
        }
        let scene = match self.memory.scene_of_node(node_id) {
            Ok(Some(scene)) => scene,
            Ok(None) | Err(ReadError::Caller(_)) => return Ok(Vec::new()),
            Err(ReadError::Store(error)) => return Err(error),
        };
        let at = self.memory.rank(scene);
        let numbers = |sql: &str, key: &dyn rusqlite::ToSql| {
            conn.prepare_cached(sql)?
                .query_map([key], |row| row.get::<_, u32>(0))?
                .collect::<Result<BTreeSet<_>, _>>()
        };
        let stated = numbers(
            "SELECT fact FROM story_fact_statements WHERE node_id = ?1",
            &node_id,
        )?;
        let given = numbers(
            "SELECT fact FROM story_scene_receipts WHERE scene = ?1",
            &scene.number,
        )?;

        let mut found = Found::default();
        for known in &changed {
            let fact = &known.fact;
            let in_text = stated.contains(&fact.number);
            if !in_text && !given.contains(&fact.number) {
                continue;
            }
            // A question was left out of the text, whatever became of it.
            let was_question = fact.disputes.is_some();
            match fact.status {
                StoryFactStatus::Retired => {
                    let was =
                        (!was_question || fact.source == StoryFactSource::Writer).then_some(fact);
                    let now = self.successor(known);
                    // What replaced a given fact may only start later.
                    let now = now.filter(|now| in_text || self.has_begun(now, at));
                    if in_text || now.is_some() {
                        found.add(was, now);
                    }
                }
                StoryFactStatus::Current if in_text && was_question => {
                    found.add(None, Some(fact));
                }
                StoryFactStatus::Current | StoryFactStatus::Question => {}
            }
        }
        self.compare_addresses(&changed, &given, scene.number, at, text, &mut found)?;
        Ok(found.causes)
    }

    /// The values entering the scene now, against those it was given.
    fn compare_addresses(
        &self,
        changed: &[&Known],
        given: &BTreeSet<u32>,
        scene: u32,
        at: usize,
        text: &str,
        found: &mut Found,
    ) -> Result<(), HistoryStoreError> {
        let addresses: Vec<String> = changed
            .iter()
            .filter(|known| known.fact.kind != StoryFactKind::Event)
            .map(|known| known.fact.address.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if addresses.is_empty() {
            return Ok(());
        }
        let conn = self.memory.conn;
        let order = &self.memory.order;
        let select = Select::Addresses(&addresses);
        let entering = facts::current(conn, order, at, &select)?;
        let leaving = facts::current(conn, order, at + 1, &select)?;
        let fresh: HashSet<u32> = changed.iter().map(|known| known.fact.number).collect();
        let mut named: Option<HashSet<String>> = None;
        for address in &addresses {
            let was = given
                .iter()
                .filter_map(|number| Some(&self.facts.get(number)?.fact))
                .rfind(|fact| fact.address == *address);
            let values = match was {
                Some(was) if was.from_scene == Some(scene) => &leaving,
                _ => &entering,
            };
            let now = values.iter().find(|fact| fact.address == *address);
            match (was, now) {
                (Some(was), Some(now)) if !was.same_as(now) => found.add(Some(was), Some(now)),
                (Some(was), None) => found.add(Some(was), None),
                (None, Some(now)) if fresh.contains(&now.number) && worth_a_look(now) => {
                    let named = named.get_or_insert_with(|| {
                        self.memory
                            .cast
                            .mentioned(text)
                            .into_iter()
                            .map(|entry| entry.id.clone())
                            .collect()
                    });
                    if now.named().any(|entry| named.contains(&entry.node_id)) {
                        found.add(None, Some(now));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The fact that stands where a revised one stood.
    fn successor(&self, known: &Known) -> Option<&Fact> {
        let mut next = known.replaced_by;
        for _ in 0..self.facts.len() {
            let known = self.facts.get(&next?)?;
            if known.fact.status == StoryFactStatus::Current {
                return Some(&known.fact);
            }
            next = known.replaced_by;
        }
        None
    }

    fn has_begun(&self, fact: &Fact, at: usize) -> bool {
        facts::start_rank(fact, &self.memory.order).is_none_or(|start| start <= at)
    }
}

/// A scene that was told nothing of a kind may still clash with it. That is
/// likely for the writer's own word, and for the AI's only where a new value
/// rules out any other.
fn worth_a_look(fact: &Fact) -> bool {
    fact.source == StoryFactSource::Writer
        || fact.kind.holds_one_value()
        || fact.kind == StoryFactKind::Holds
}

/// Causes in the order found, each fact in one of them only.
#[derive(Default)]
struct Found {
    causes: Vec<KeyedCause>,
    used: HashSet<u32>,
}

impl Found {
    fn add(&mut self, was: Option<&Fact>, now: Option<&Fact>) {
        let numbers = || was.iter().chain(&now).map(|fact| fact.number);
        if numbers().next().is_none() || numbers().any(|number| self.used.contains(&number)) {
            return;
        }
        if was.zip(now).is_some_and(|(was, now)| was.same_as(now)) {
            self.used.extend(numbers());
            return;
        }
        let part =
            |fact: Option<&Fact>| fact.map_or_else(String::new, |fact| fact.number.to_string());
        self.used.extend(numbers());
        self.causes.push((
            format!("story:{}:{}", part(was), part(now)),
            StoryImpactCause {
                was: was.map(says),
                now: now.map(says),
            },
        ));
    }
}
