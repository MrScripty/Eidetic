//! Questions about the writer's own words, found without a model.
//!
//! Only whole sentences of a few plain shapes are read, such as "Mara is alive",
//! and only against facts a scene cannot simply move on from. It misses most
//! contradictions on purpose: a wrong question costs the writer more than a
//! missed one, which the model may still raise.
use eidetic_core::contracts::*;
use eidetic_core::timeline::node::{NodeContent, NodeId};
use rusqlite::Connection;

use super::facts::{self, Fact, Select, address};
use super::names::{Cast, Entry, Lookup, plain};
use super::order::Scene;
use super::read::{Memory, ReadError};
use super::record::{NewFact, asked_before, fact_id, insert_question, says_the_same, set_status};
use crate::history_store::{self, HistoryStoreError};
use crate::script_scene_layout::{self, SceneLayout};

/// Something the writer's text says, and the block it says it in.
struct Said {
    draft: StoryFactDraft,
    block: Option<ScriptBlockId>,
}

/// Whether the scene a question came from still says it.
pub(super) fn still_said(memory: &Memory<'_>, question: &Fact) -> Result<bool, ReadError> {
    let Some(scene) = question
        .from_scene
        .and_then(|scene| memory.order.get(scene))
    else {
        return Ok(false);
    };
    Ok(said_in(memory, scene)?
        .iter()
        .any(|said| said.draft.kind == question.kind && says_the_same(question, &said.draft)))
}

/// Questions about words that are no longer in the scene.
fn no_longer_said(memory: &Memory<'_>, node: NodeId) -> Result<Vec<Fact>, ReadError> {
    let Some(scene) = memory.scene_of_node(&node.0.to_string())? else {
        return Ok(Vec::new());
    };
    let mut gone = Vec::new();
    for question in facts::questions(memory.conn)? {
        if question.source == StoryFactSource::Imported
            && question.from_scene == Some(scene.number)
            && !still_said(memory, &question)?
        {
            gone.push(question);
        }
    }
    Ok(gone)
}

/// Ask the writer about each place where a scene's notes or their own lines
/// disagree with a known fact, and drop questions about words that are gone.
/// Returns how many questions changed.
pub(crate) fn raise(
    conn: &mut Connection,
    node: NodeId,
    created_at_ms: u64,
) -> Result<usize, HistoryStoreError> {
    super::create_schema(conn)?;
    let (found, gone) = {
        let tx = conn.unchecked_transaction()?;
        let memory = Memory::load(&tx)?;
        find(&memory, node)
            .and_then(|found| Ok((found, no_longer_said(&memory, node)?)))
            .map_err(|error| match error {
                ReadError::Store(error) => error,
                ReadError::Caller(message) => HistoryStoreError::InvalidValue(message),
            })?
    };
    if found.is_empty() && gone.is_empty() {
        return Ok(0);
    }
    let command = CommandEnvelope::new(RecordStoryFactsCommand {
        source: StoryFactSource::Imported,
        facts: found.iter().map(|(draft, _)| draft.clone()).collect(),
        origin: None,
    });
    let event = ChangeEvent::new(
        command.id,
        ChangeEventKind::Import,
        format!("ask about {} story fact(s)", found.len()),
    )
    .with_created_at_ms(created_at_ms);
    history_store::record_change_with(
        conn,
        &command,
        "story_memory.ask_writer",
        &event,
        &[],
        |tx| {
            let order = super::StoryOrder::load(tx)?;
            for (index, (draft, against)) in found.iter().enumerate() {
                let new = question(fact_id(command.id, index), draft);
                insert_question(tx, &order, &new, *against, &event, index)?;
            }
            for (index, question) in gone.iter().enumerate() {
                let retired = StoryFactStatus::Retired;
                set_status(tx, question, retired, None, &event, found.len() + index)?;
            }
            Ok(())
        },
    )?;
    Ok(found.len() + gone.len())
}

/// The text may be the writer's or an outline's, so it is not a writer's fact
/// until they say so.
fn question(id: String, draft: &StoryFactDraft) -> NewFact<'_> {
    NewFact {
        id,
        draft,
        source: StoryFactSource::Imported,
        origin: None,
        replaces: None,
    }
}

fn find(memory: &Memory<'_>, node: NodeId) -> Result<Vec<(StoryFactDraft, u32)>, ReadError> {
    let Some(scene) = memory.scene_of_node(&node.0.to_string())? else {
        return Ok(Vec::new());
    };
    let here = node_id(&scene.node_id)?;
    let mut found: Vec<(StoryFactDraft, u32)> = Vec::new();
    for Said { mut draft, block } in said_in(memory, scene)? {
        let about: Vec<String> = std::iter::once(&draft.subject)
            .chain(&draft.object)
            .map(|entry| entry.as_str().to_owned())
            .collect();
        let known = facts::current(
            memory.conn,
            &memory.order,
            memory.rank(scene),
            &Select::About(&about),
        )?;
        let Some(against) = known.iter().find(|fact| contradicts(&draft, fact)) else {
            continue;
        };
        draft.from_scene = Some(here);
        draft.stated_scene = Some(here);
        draft
            .evidence
            .extend(block.map(|block_id| StoryFactEvidence::ScriptBlock { block_id }));
        let own_address = address(&question(String::new(), &draft).parts());
        let twice = found
            .iter()
            .any(|(other, number)| *number == against.number && other.kind == draft.kind);
        // Turning the AI down says nothing about the writer's own words.
        let asked = asked_before(memory.conn, &draft, &own_address, against.number)?
            .iter()
            .any(|asked| {
                asked.status == StoryFactStatus::Question
                    || asked.source == StoryFactSource::Imported
            });
        if !twice && !asked {
            found.push((draft, against.number));
        }
    }
    found.truncate(STORY_FACT_MAX_BATCH);
    Ok(found)
}

fn node_id(id: &str) -> Result<NodeId, HistoryStoreError> {
    uuid::Uuid::parse_str(id)
        .map(NodeId)
        .map_err(|error| HistoryStoreError::InvalidId(error.to_string()))
}

/// Where someone is and what they hold may change in any scene, so those count
/// only against a fact that was given an end and has not reached it.
fn contradicts(said: &StoryFactDraft, fact: &Fact) -> bool {
    if fact.kind != said.kind || fact.holder.is_some() {
        return false;
    }
    let same_subject = fact.subject.node_id == said.subject.as_str();
    let place_or_thing = fact.object.as_ref().map(|object| object.node_id.as_str());
    let same_object = place_or_thing == said.object.as_ref().map(BibleGraphNodeId::as_str);
    let lasts = fact.until_scene.is_some() && place_or_thing.is_some();
    match said.kind {
        StoryFactKind::Life => {
            same_subject
                && alive(fact.value.as_deref(), fact.negated)
                    != alive(said.value.as_deref(), said.negated)
        }
        StoryFactKind::Location => lasts && same_subject && same_object == fact.negated,
        StoryFactKind::Holds => lasts && same_object && same_subject == fact.negated,
        _ => false,
    }
}

fn alive(value: Option<&str>, negated: bool) -> bool {
    (value.map(plain).as_deref() == Some("alive")) != negated
}

/// What the notes and the writer's own passages say, for the scene and its beats.
fn said_in(memory: &Memory<'_>, scene: &Scene) -> Result<Vec<Said>, ReadError> {
    let cast = &memory.cast;
    let mut said = Vec::new();
    let mut statement = memory.conn.prepare_cached(
        "SELECT id, content_json FROM nodes
         WHERE id = ?1 OR (parent_id = ?1 AND level = 'Beat')
         ORDER BY level = 'Beat', start_ms, sort_order",
    )?;
    let parts = statement
        .query_map([&scene.node_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, content) in parts {
        let content: NodeContent = serde_json::from_str(&content).unwrap_or_default();
        said.extend(
            statements(&content.notes)
                .filter_map(|text| read(cast, text))
                .map(|draft| Said { draft, block: None }),
        );
        let segment = script_scene_layout::segment_id(node_id(&id)?);
        let blocks = crate::script_store::load_blocks(memory.conn, &segment)?;
        for passage in SceneLayout::read(&blocks)?.receipt()?.anchors {
            let drafts: Vec<StoryFactDraft> = match passage.block_kind {
                ScriptBlockKind::Action | ScriptBlockKind::Note => statements(&passage.text)
                    .filter_map(|text| read(cast, text))
                    .collect(),
                // A line spoken on screen, and not as a voice from elsewhere.
                ScriptBlockKind::Character if !passage.text.contains('(') => {
                    person(cast, &passage.text)
                        .and_then(|entry| draft(entry, StoryFactKind::Life, Value::Text("alive")))
                        .into_iter()
                        .collect()
                }
                _ => continue,
            };
            said.extend(drafts.into_iter().map(|draft| Said {
                draft,
                block: Some(passage.block_id.clone()),
            }));
        }
    }
    Ok(said)
}

/// Sentences told as true. Questions, quotations and any speech typed under a
/// name in capitals are what someone says, and not what is so.
fn statements(text: &str) -> impl Iterator<Item = &str> {
    text.split("\n\n")
        .filter(|paragraph| {
            let first = paragraph.trim().lines().next().unwrap_or_default();
            !first.chars().any(char::is_alphabetic) || first.chars().any(char::is_lowercase)
        })
        .flat_map(|paragraph| paragraph.split_inclusive(['.', '!', '?', ';', '\n']))
        .filter(|sentence| !sentence.contains(['?', '"', '\u{201c}', '\u{201d}']))
}

fn read(cast: &Cast, sentence: &str) -> Option<StoryFactDraft> {
    let sentence = plain(sentence);
    let end = [" and ", " but "]
        .iter()
        .filter_map(|join| sentence.find(join))
        .min()
        .unwrap_or(sentence.len());
    let sentence = &sentence[..end];
    if let Some((name, state)) = sentence.split_once(" is ") {
        let entry = person(cast, name)?;
        let state = ["still ", "now "]
            .iter()
            .find_map(|word| state.strip_prefix(word))
            .unwrap_or(state);
        let life = match state {
            "alive" | "not dead" => Some("alive"),
            "dead" | "not alive" => Some("dead"),
            _ => None,
        };
        if let Some(life) = life {
            return draft(entry, StoryFactKind::Life, Value::Text(life));
        }
        let place = ["at ", "in "]
            .iter()
            .find_map(|word| state.strip_prefix(word))?;
        let place = named(cast, place).filter(|place| place.schema == "location")?;
        return draft(entry, StoryFactKind::Location, Value::Entry(place));
    }
    [" holds ", " has ", " carries "].iter().find_map(|verb| {
        let (name, thing) = sentence.split_once(verb)?;
        let entry = person(cast, name)?;
        let thing = named(cast, thing).filter(|thing| thing.schema == "prop")?;
        draft(entry, StoryFactKind::Holds, Value::Entry(thing))
    })
}

enum Value<'a> {
    Text(&'a str),
    Entry(&'a Entry),
}

fn draft(subject: &Entry, kind: StoryFactKind, value: Value<'_>) -> Option<StoryFactDraft> {
    let mut draft = StoryFactDraft::new(BibleGraphNodeId::new(&subject.id).ok()?, kind, "");
    match value {
        Value::Text(text) => draft.value = Some(text.to_owned()),
        Value::Entry(entry) => {
            draft.value = None;
            draft.object = Some(BibleGraphNodeId::new(&entry.id).ok()?);
        }
    }
    Some(draft)
}

fn person<'a>(cast: &'a Cast, name: &str) -> Option<&'a Entry> {
    named(cast, name).filter(|entry| entry.schema == "character")
}

/// The one entry with exactly this name; part of a name counts only for people.
fn named<'a>(cast: &'a Cast, name: &str) -> Option<&'a Entry> {
    let Lookup::Found(entry) = cast.find(name, false) else {
        return None;
    };
    cast.search_names_of(&entry.id)
        .contains(&plain(name))
        .then_some(entry)
}
