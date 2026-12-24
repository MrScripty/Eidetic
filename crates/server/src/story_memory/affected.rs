//! Which written scenes a fact matters to.
use std::collections::HashMap;

use eidetic_core::contracts::{StoryFactSource, StoryFactStatus, StoryTouchReason};

use super::facts::{self, Fact};
use super::read::{Answer, Memory, ReadError, wrong};
use super::render::{clip, fact_line, statement};

const AFFECTED_SCENES: usize = 12;

#[derive(Debug, Clone, serde::Serialize)]
pub struct Affected {
    pub scene: String,
    pub scene_number: u32,
    pub old: Option<Fact>,
    pub new: Option<Fact>,
    pub why: StoryTouchReason,
}

impl Memory<'_> {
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
    /// is about, with the reason.
    fn scenes_linked_to(&self, fact: &Fact) -> Result<HashMap<u32, StoryTouchReason>, ReadError> {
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
                    .or_insert_with(|| StoryTouchReason::Mentions {
                        name: named.name.clone(),
                    });
            }
        }
        let mut statement = self.conn.prepare_cached(
            "SELECT DISTINCT r.scene FROM story_facts f
             JOIN story_scene_receipts r ON r.fact = f.number WHERE f.address = ?1",
        )?;
        for scene in statement.query_map([&fact.address], |row| row.get(0))? {
            links.insert(scene?, StoryTouchReason::WrittenFromIt);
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
                match &item.why {
                    StoryTouchReason::WrittenFromIt => "was written from it".to_owned(),
                    StoryTouchReason::Mentions { name } => format!("names {name}"),
                },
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
