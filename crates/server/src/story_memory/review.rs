//! Story memory as the interface shows it: questions, what a scene decided, and
//! the writer's corrections. Everything is in plain words, without handles.
use eidetic_core::contracts::*;
use eidetic_core::timeline::node::NodeId;
use rusqlite::{Connection, OptionalExtension};

use super::contradictions;
use super::facts::{self, Fact};
use super::names::{Cast, Lookup, plain};
use super::order::Scene;
use super::read::{Memory, ReadError, wrong};
use super::render::{clip, statement};
use crate::history_store::HistoryStoreError;

const LINE_CHARS: usize = 200;

/// The fact as a sentence for the writer, without its kind's name.
pub(super) fn says(fact: &Fact) -> String {
    match fact.kind {
        StoryFactKind::Health
        | StoryFactKind::Restraint
        | StoryFactKind::Condition
        | StoryFactKind::Appearance
        | StoryFactKind::Trait
            if fact.holder.is_none() =>
        {
            let text = fact.value.as_deref().unwrap_or_default();
            let not = if fact.negated { "not " } else { "" };
            format!("{}: {not}{text}", fact.subject.name)
        }
        _ => statement(fact),
    }
}

impl Memory<'_> {
    /// Every open question that still stands, oldest first.
    pub fn open_questions(&self) -> Result<Vec<StoryQuestion>, ReadError> {
        let mut open = Vec::new();
        for fact in facts::questions(self.conn)? {
            // The writer may have changed the words a question was about.
            if fact.source == StoryFactSource::Imported && !contradictions::still_said(self, &fact)?
            {
                continue;
            }
            let against = fact
                .disputes
                .map(|number| facts::by_number(self.conn, number))
                .transpose()?
                .flatten();
            open.push(StoryQuestion {
                still_established: against
                    .as_ref()
                    .is_some_and(|against| against.status == StoryFactStatus::Current),
                established: against
                    .map(|against| self.shown_statement(&against))
                    .transpose()?,
                scenes: self.touched_scenes(&fact)?,
                wants: self.shown_statement(&fact)?,
            });
        }
        Ok(open)
    }

    /// What became true in a scene, or was first said there.
    pub fn scene_statements(&self, node: NodeId) -> Result<SceneStatementsProjection, ReadError> {
        let Some(scene) = self.scene_of_node(&node.0.to_string())? else {
            return wrong("That scene no longer exists.".to_owned());
        };
        let statements = facts::list(
            self.conn,
            "(f.from_scene = ?1 OR f.stated_scene = ?1) AND f.status = 'current'
             ORDER BY f.from_order, f.number",
            scene.number,
        )?
        .iter()
        .map(|fact| self.shown_statement(fact))
        .collect::<Result<_, _>>()?;
        Ok(SceneStatementsProjection {
            scene: scene_ref(scene)?,
            statements,
        })
    }

    /// Written scenes a fact matters to, in story order.
    pub fn touched_scenes(&self, fact: &Fact) -> Result<Vec<StoryTouchedScene>, ReadError> {
        self.affected(fact)?
            .into_iter()
            .filter_map(|affected| Some((self.order.get(affected.scene_number)?, affected.why)))
            .map(|(scene, reason)| {
                Ok(StoryTouchedScene {
                    scene: scene_ref(scene)?,
                    reason,
                })
            })
            .collect()
    }

    fn shown_statement(&self, fact: &Fact) -> Result<StoryStatement, ReadError> {
        Ok(StoryStatement {
            fact: fact.number,
            event_id: fact.event_id,
            says: says(fact),
            origin: match fact.source {
                StoryFactSource::Writer => StoryStatementOrigin::Writer,
                StoryFactSource::Ai => StoryStatementOrigin::Ai,
                StoryFactSource::Imported => match line_behind(self.conn, fact.number)? {
                    Some(text) => StoryStatementOrigin::Line { text },
                    None => StoryStatementOrigin::Note,
                },
            },
            scene: fact
                .from_scene
                .and_then(|scene| self.order.get(scene))
                .map(scene_ref)
                .transpose()?,
            edit: edit(&self.cast, fact),
        })
    }

    /// The fact with the writer's value in place of its own. The error tells
    /// the writer what is wrong with the value.
    pub fn with_value(&self, fact: &Fact, value: &str) -> Result<StoryFactDraft, String> {
        let value = value.trim();
        if value.is_empty() {
            return Err("Write what is true instead.".into());
        }
        let length = value.chars().count();
        if length > STORY_FACT_MAX_CHARS {
            return Err(format!(
                "That is {length} characters. Keep it under {STORY_FACT_MAX_CHARS}."
            ));
        }
        let id = |id: &str| BibleGraphNodeId::new(id).map_err(|error| error.to_string());
        let scene = |number: Option<u32>| {
            number
                .and_then(|number| self.order.get(number))
                .and_then(|scene| node_id(scene).ok())
        };
        let mut draft = StoryFactDraft {
            subject: id(&fact.subject.node_id)?,
            kind: fact.kind,
            object: None,
            value: Some(value.to_owned()),
            negated: false,
            holder: fact.holder.as_ref().map(|h| id(&h.node_id)).transpose()?,
            stance: fact.stance,
            from_scene: scene(fact.from_scene),
            from_order: None,
            until_scene: scene(fact.until_scene),
            stated_scene: scene(fact.stated_scene),
            evidence: Vec::new(),
        };
        let entry = |schema: &str| match self.cast.find(value, false) {
            Lookup::Found(entry) if entry.schema == schema => Some(entry),
            _ => None,
        };
        match (fact.kind, &fact.object) {
            (StoryFactKind::Life, _) => {
                let state = plain(value);
                if !matches!(state.as_str(), "alive" | "dead") {
                    return Err("Choose alive or dead.".into());
                }
                draft.value = Some(state);
            }
            (StoryFactKind::Location, _) => {
                if let Some(place) = entry("location") {
                    draft.object = Some(id(&place.id)?);
                    draft.value = None;
                }
            }
            (StoryFactKind::Holds, Some(thing)) => {
                draft.object = Some(id(&thing.node_id)?);
                draft.value = None;
                if value == STORY_HELD_BY_NO_ONE {
                    draft.negated = true;
                } else {
                    let Some(person) = entry("character") else {
                        return Err(format!("{value} is not a character in the bible."));
                    };
                    draft.subject = id(&person.id)?;
                }
            }
            (kind, object) => {
                draft.negated = fact.negated && !kind.holds_one_value();
                if kind == StoryFactKind::Relationship {
                    draft.object = object.as_ref().map(|o| id(&o.node_id)).transpose()?;
                }
            }
        }
        Ok(draft)
    }
}

fn edit(cast: &Cast, fact: &Fact) -> StoryValueEdit {
    let names = |schema: &str| {
        cast.of_schema(schema)
            .map(|entry| entry.shown.clone())
            .collect::<Vec<_>>()
    };
    let object = fact.object.as_ref().map(|object| object.name.as_str());
    let words = fact.value.as_deref();
    let (about, value, choices, only_choices) = match (fact.kind, object) {
        (StoryFactKind::Life, _) => (
            fact.subject.name.clone(),
            words.unwrap_or_default().to_owned(),
            vec!["alive".to_owned(), "dead".to_owned()],
            true,
        ),
        (StoryFactKind::Location, _) => (
            fact.subject.name.clone(),
            object.or(words).unwrap_or_default().to_owned(),
            names("location"),
            false,
        ),
        (StoryFactKind::Holds, Some(thing)) => {
            let mut people = names("character");
            people.push(STORY_HELD_BY_NO_ONE.to_owned());
            let holder = match (fact.negated, cast.get(&fact.subject.node_id)) {
                (true, _) => STORY_HELD_BY_NO_ONE.to_owned(),
                (false, Some(entry)) => entry.shown.clone(),
                (false, None) => fact.subject.name.clone(),
            };
            (thing.to_owned(), holder, people, true)
        }
        (StoryFactKind::Relationship, Some(other)) => (
            format!("{} to {other}", fact.subject.name),
            words.unwrap_or_default().to_owned(),
            Vec::new(),
            false,
        ),
        _ => (
            fact.subject.name.clone(),
            words.or(object).unwrap_or_default().to_owned(),
            Vec::new(),
            false,
        ),
    };
    StoryValueEdit {
        kind: fact.kind,
        about,
        value,
        choices,
        only_choices,
    }
}

fn node_id(scene: &Scene) -> Result<NodeId, HistoryStoreError> {
    uuid::Uuid::parse_str(&scene.node_id)
        .map(NodeId)
        .map_err(|error| HistoryStoreError::InvalidId(error.to_string()))
}

fn scene_ref(scene: &Scene) -> Result<StorySceneRef, HistoryStoreError> {
    Ok(StorySceneRef {
        node_id: node_id(scene)?,
        title: scene.title.clone(),
    })
}

/// The writer's saved line a question was read from.
fn line_behind(conn: &Connection, fact: u32) -> Result<Option<String>, HistoryStoreError> {
    let text: Option<String> = conn
        .query_row(
            "SELECT b.text FROM story_facts f, json_each(f.evidence_json) e
             JOIN script_blocks b ON b.id = e.value ->> 'block_id'
             WHERE f.number = ?1 AND b.deleted_event_id IS NULL LIMIT 1",
            [fact],
            |row| row.get(0),
        )
        .optional()?;
    Ok(text.map(|text| clip(&text, LINE_CHARS)))
}
