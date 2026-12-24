//! Writing facts, placements and receipts through the project's command history.
use std::collections::HashMap;

use eidetic_core::contracts::*;
use eidetic_core::story::scene_order::{Placement, placement_cycle};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::Serialize;

use super::facts::{self, AddressParts, Fact, Select, address, opposite_address};
use super::names::plain;
use super::order::StoryOrder;
use super::render::fact_line;
use crate::command_service_support::derived_command_uuid;
use crate::history_store::{self, HistoryStoreError, RecordChangeOutcome};

/// What happened to one fact in a batch.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum FactOutcome {
    Saved {
        fact: Box<Fact>,
        /// The value this one takes over from.
        replaces: Option<Box<Fact>>,
        /// A different value already settled for a later scene.
        later: Option<Box<Fact>>,
        /// Facts of the same kind that are still true beside it.
        beside: Vec<Fact>,
    },
    AlreadyKnown {
        fact: Box<Fact>,
    },
    /// Not true yet: it disagrees with the writer's own fact.
    AskedWriter {
        fact: Box<Fact>,
        against: Box<Fact>,
    },
    Refused {
        reason: String,
    },
}

impl FactOutcome {
    fn stored(&self) -> bool {
        matches!(self, Self::Saved { .. } | Self::AskedWriter { .. })
    }
}

/// How recently the caller read what it is about to change.
#[derive(Clone, Default)]
pub(crate) struct ReadClock {
    pub default: i64,
    pub by_entry: HashMap<String, i64>,
}

impl ReadClock {
    /// The newest change this caller could have seen.
    pub fn now(conn: &Connection) -> Result<i64, HistoryStoreError> {
        Ok(conn.query_row(
            "SELECT COALESCE(MAX(rowid), 0) FROM change_events",
            [],
            |r| r.get(0),
        )?)
    }

    fn for_fact(&self, draft: &StoryFactDraft) -> i64 {
        std::iter::once(&draft.subject)
            .chain(&draft.object)
            .filter_map(|entry| self.by_entry.get(entry.as_str()))
            .copied()
            .max()
            .unwrap_or(self.default)
    }
}

pub(crate) fn record_facts(
    conn: &mut Connection,
    command: &CommandEnvelope<RecordStoryFactsCommand>,
    read: Option<&ReadClock>,
    created_at_ms: u64,
) -> Result<(RecordChangeOutcome, Vec<FactOutcome>), HistoryStoreError> {
    const PAYLOAD: &str = "story_memory.record_facts";
    super::create_schema(conn)?;
    let payload = &command.payload;
    if payload.facts.is_empty() || payload.facts.len() > STORY_FACT_MAX_BATCH {
        return Err(HistoryStoreError::InvalidValue(format!(
            "record between 1 and {STORY_FACT_MAX_BATCH} facts at a time"
        )));
    }
    let event = ChangeEvent::new(
        command.id,
        match payload.source {
            StoryFactSource::Writer => ChangeEventKind::UserEdit,
            StoryFactSource::Ai => ChangeEventKind::AgentWorkflow,
            StoryFactSource::Imported => ChangeEventKind::Import,
        },
        format!("record {} story fact(s)", payload.facts.len()),
    )
    .with_created_at_ms(created_at_ms);
    let mut outcomes = Vec::new();
    let result = history_store::record_change_with(conn, command, PAYLOAD, &event, &[], |tx| {
        let order = StoryOrder::load(tx)?;
        for (index, draft) in payload.facts.iter().enumerate() {
            let new = NewFact {
                id: fact_id(command.id, index),
                draft,
                source: payload.source,
                origin: payload.origin.as_ref(),
                replaces: None,
            };
            let outcome = decide(tx, &order, &new, read, &event, index)?;
            outcomes.push(outcome);
        }
        if outcomes.iter().any(FactOutcome::stored) {
            Ok(())
        } else {
            // Roll back: a batch that changes nothing leaves no history.
            Err(HistoryStoreError::InvalidValue(
                "no story fact saved".into(),
            ))
        }
    });
    match result {
        Ok(RecordChangeOutcome::AlreadyRecorded) => {
            let outcomes = (0..payload.facts.len())
                .map(|index| replayed(conn, &fact_id(command.id, index)))
                .collect::<Result<_, _>>()?;
            Ok((RecordChangeOutcome::AlreadyRecorded, outcomes))
        }
        Ok(outcome) => Ok((outcome, outcomes)),
        Err(_)
            if outcomes.len() == payload.facts.len()
                && !outcomes.iter().any(FactOutcome::stored) =>
        {
            Ok((RecordChangeOutcome::AlreadyRecorded, outcomes))
        }
        Err(error) => Err(error),
    }
}

fn replayed(conn: &Connection, id: &str) -> Result<FactOutcome, HistoryStoreError> {
    let number: Option<u32> = conn
        .query_row("SELECT number FROM story_facts WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    let fact = number
        .map(|number| facts::by_number(conn, number))
        .transpose()?
        .flatten();
    Ok(match fact {
        Some(fact) => FactOutcome::AlreadyKnown {
            fact: Box::new(fact),
        },
        None => FactOutcome::Refused {
            reason: "This was already sent and was not saved then.".into(),
        },
    })
}

fn fact_id(command: CommandId, index: usize) -> String {
    derived_command_uuid(command, format!("story-fact-{index}").as_bytes()).to_string()
}

struct NewFact<'a> {
    id: String,
    draft: &'a StoryFactDraft,
    source: StoryFactSource,
    origin: Option<&'a StoryFactOrigin>,
    replaces: Option<u32>,
}

impl NewFact<'_> {
    fn parts(&self) -> AddressParts<'_> {
        AddressParts {
            fact_id: &self.id,
            subject: self.draft.subject.as_str(),
            kind: self.draft.kind,
            object: self.draft.object.as_ref().map(BibleGraphNodeId::as_str),
            value: self.draft.value.as_deref(),
            negated: self.draft.negated,
            holder: self.draft.holder.as_ref().map(BibleGraphNodeId::as_str),
            stance: self.draft.stance,
        }
    }
}

/// Scene numbers for a draft, once every reference is known to be good.
struct Span {
    from: Option<u32>,
    until: Option<u32>,
    stated: Option<u32>,
    /// How many scenes have happened once the fact holds.
    after: usize,
}

fn decide(
    tx: &Transaction<'_>,
    order: &StoryOrder,
    new: &NewFact<'_>,
    read: Option<&ReadClock>,
    event: &ChangeEvent,
    index: usize,
) -> Result<FactOutcome, HistoryStoreError> {
    let span = match check(tx, order, new)? {
        Ok(span) => span,
        Err(reason) => return Ok(FactOutcome::Refused { reason }),
    };
    let own_address = address(&new.parts());
    let addresses: Vec<String> = std::iter::once(own_address.clone())
        .chain(opposite_address(&new.parts()))
        .collect();
    let by_writer = new.source == StoryFactSource::Writer;

    if let (Some(read), false) = (read, by_writer) {
        if let Some(changed) = changed_since(tx, order, new, read, &addresses)? {
            return Ok(FactOutcome::Refused {
                reason: format!(
                    "This changed while you were working: {}. Call look_up for {} and send the fact again if it still applies.",
                    fact_line(&changed),
                    changed.subject.name
                ),
            });
        }
    }

    // Judge against what holds once the starting scene is over, which includes
    // what the writer put in that same scene.
    let known = facts::current(tx, order, span.after, &Select::Addresses(&addresses))?;
    let at_address = known.iter().find(|fact| fact.address == own_address);
    if let Some(same) = at_address.filter(|fact| says_the_same(fact, new.draft)) {
        // A writer who says it again for a later scene means it holds there,
        // whatever is put in between.
        if !by_writer || (same.source == StoryFactSource::Writer && same.from_scene == span.from) {
            return Ok(FactOutcome::AlreadyKnown {
                fact: Box::new(same.clone()),
            });
        }
    }
    let disagrees = |fact: &&Fact| {
        fact.source == StoryFactSource::Writer
            && if fact.address == own_address {
                !says_the_same(fact, new.draft)
            } else {
                fact.subject.node_id == new.draft.subject.as_str()
            }
    };
    let against = known.iter().find(disagrees).filter(|fact| {
        // The writer may move on from their own fact in a later scene. Two
        // values for one moment are a question, unless an order was given.
        !by_writer || (fact.from_scene == span.from && new.draft.from_order.is_none())
    });

    let status = match against {
        Some(_) => StoryFactStatus::Question,
        None => StoryFactStatus::Current,
    };
    let number = insert(
        tx,
        new,
        &span,
        &own_address,
        status,
        against.map(|fact| fact.number),
        event,
        index,
    )?;
    let fact = Box::new(stored(tx, number)?);
    if let Some(against) = against {
        return Ok(FactOutcome::AskedWriter {
            fact,
            against: Box::new(against.clone()),
        });
    }
    let later = facts::later(
        tx,
        order,
        span.after,
        &Select::Addresses(std::slice::from_ref(&own_address)),
    )?
    .into_iter()
    .find(|later| !later.same_as(&fact))
    .map(Box::new);
    Ok(FactOutcome::Saved {
        replaces: at_address.map(|fact| Box::new(fact.clone())),
        later,
        beside: beside(tx, order, span.after, &fact)?,
        fact,
    })
}

/// Goals and ties between two people can both hold at once, so an old one is
/// shown to the caller instead of being ended for them.
fn beside(
    tx: &Transaction<'_>,
    order: &StoryOrder,
    after: usize,
    fact: &Fact,
) -> Result<Vec<Fact>, HistoryStoreError> {
    if !matches!(fact.kind, StoryFactKind::Goal | StoryFactKind::Relationship) || fact.negated {
        return Ok(Vec::new());
    }
    let about = [fact.subject.node_id.clone()];
    let mut facts = facts::current(tx, order, after, &Select::About(&about))?;
    facts.retain(|other| {
        other.number != fact.number
            && other.kind == fact.kind
            && !other.negated
            && other.holder == fact.holder
            && other.subject == fact.subject
            && (fact.kind == StoryFactKind::Goal || other.object == fact.object)
    });
    facts.truncate(3);
    Ok(facts)
}

fn says_the_same(fact: &Fact, draft: &StoryFactDraft) -> bool {
    fact.subject.node_id == draft.subject.as_str()
        && fact.negated == draft.negated
        && fact.object.as_ref().map(|object| object.node_id.as_str())
            == draft.object.as_ref().map(BibleGraphNodeId::as_str)
        && fact.value.as_deref().map(plain) == draft.value.as_deref().map(plain)
}

/// A fact at the same address that someone else wrote after the caller's read.
fn changed_since(
    tx: &Transaction<'_>,
    order: &StoryOrder,
    new: &NewFact<'_>,
    read: &ReadClock,
    addresses: &[String],
) -> Result<Option<Fact>, HistoryStoreError> {
    let number: Option<u32> = tx
        .query_row(
            "SELECT f.number FROM story_facts f JOIN change_events e ON e.id = f.updated_event_id
             WHERE f.address IN (SELECT value FROM json_each(?1)) AND f.status <> 'question'
               AND e.rowid > ?2 AND f.run_id IS NOT ?3
             ORDER BY e.rowid DESC LIMIT 1",
            params![
                serde_json::to_string(addresses)?,
                read.for_fact(new.draft),
                new.origin.map(|origin| origin.run_id.as_str()),
            ],
            |row| row.get(0),
        )
        .optional()?;
    let Some(number) = number else {
        return Ok(None);
    };
    Ok(facts::by_number(tx, number)?.filter(|fact| {
        // A change in a scene that has not happened yet does not affect this one.
        fact.from_scene
            .and_then(|scene| order.rank(scene))
            .is_none_or(|rank| {
                new.draft
                    .from_scene
                    .and_then(|scene| order.by_node(&scene.0.to_string()))
                    .and_then(|scene| order.rank(scene.number))
                    .is_some_and(|own| rank <= own)
            })
    }))
}

fn check(
    tx: &Transaction<'_>,
    order: &StoryOrder,
    new: &NewFact<'_>,
) -> Result<Result<Span, String>, HistoryStoreError> {
    let draft = new.draft;
    if draft.object.is_none() && draft.value.as_deref().is_none_or(|v| v.trim().is_empty()) {
        return Ok(Err("A fact needs a value.".into()));
    }
    let length = draft.value.as_deref().map_or(0, |v| v.chars().count());
    if length > STORY_FACT_MAX_CHARS {
        return Ok(Err(format!(
            "The value is {length} characters; keep it under {STORY_FACT_MAX_CHARS} and split separate facts."
        )));
    }
    if draft.holder.is_some() != draft.stance.is_some() {
        return Ok(Err(
            "Send holder and stance together: who thinks it, and whether they believe, claim or intend it.".into(),
        ));
    }
    for entry in std::iter::once(&draft.subject)
        .chain(&draft.object)
        .chain(&draft.holder)
    {
        let live: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM bible_graph_nodes
             WHERE id = ?1 AND deleted_event_id IS NULL)",
            [entry.as_str()],
            |row| row.get(0),
        )?;
        if !live {
            return Ok(Err("It names a bible entry that no longer exists.".into()));
        }
    }
    let scene = |node: &Option<eidetic_core::timeline::node::NodeId>| match node {
        None => Ok(None),
        Some(node) => order
            .by_node(&node.0.to_string())
            .map(|scene| Some(scene.number))
            .ok_or_else(|| "It names a scene that no longer exists.".to_owned()),
    };
    let (from, until, stated) = match (
        scene(&draft.from_scene),
        scene(&draft.until_scene),
        scene(&draft.stated_scene),
    ) {
        (Ok(from), Ok(until), Ok(stated)) => (from, until, stated),
        (Err(reason), _, _) | (_, Err(reason), _) | (_, _, Err(reason)) => return Ok(Err(reason)),
    };
    let rank = |scene: Option<u32>| scene.and_then(|scene| order.rank(scene));
    if until.is_some() && rank(until) < rank(from) {
        return Ok(Err(
            "It stops before it starts. Send a later scene to stop in.".into(),
        ));
    }
    if stated.is_some() && rank(stated) < rank(from) && new.source != StoryFactSource::Writer {
        return Ok(Err(format!(
            "It starts in S{} but is said in S{}, which happens earlier. Record it in the scene where it starts.",
            from.unwrap_or_default(),
            stated.unwrap_or_default()
        )));
    }
    if new.source != StoryFactSource::Writer {
        if let Some(reason) = not_a_lasting_fact(draft) {
            return Ok(Err(reason));
        }
    }
    Ok(Ok(Span {
        from,
        until,
        stated,
        after: rank(from).map_or(0, |rank| rank + 1),
    }))
}

/// Moods and postures pass within a scene. Remembering them makes later scenes
/// wrong, and they are what a small model most often tries to record.
fn not_a_lasting_fact(draft: &StoryFactDraft) -> Option<String> {
    const PASSING: &[&str] = &[
        "afraid",
        "agitated",
        "alert",
        "amused",
        "angry",
        "annoyed",
        "anxious",
        "ashamed",
        "awake",
        "bored",
        "breathing",
        "calm",
        "cold",
        "confused",
        "crouching",
        "crying",
        "curious",
        "desperate",
        "determined",
        "embarrassed",
        "excited",
        "exhausted",
        "frightened",
        "frowning",
        "frustrated",
        "furious",
        "grinning",
        "happy",
        "hesitant",
        "hungry",
        "kneeling",
        "laughing",
        "leaning",
        "listening",
        "lonely",
        "looking",
        "lying down",
        "nervous",
        "nodding",
        "panicked",
        "pacing",
        "proud",
        "quiet",
        "relaxed",
        "relieved",
        "running",
        "sad",
        "scared",
        "shaking",
        "shocked",
        "silent",
        "sitting",
        "sleepy",
        "smiling",
        "standing",
        "staring",
        "surprised",
        "suspicious",
        "tense",
        "tired",
        "trembling",
        "uneasy",
        "upset",
        "waiting",
        "walking",
        "watching",
        "weeping",
        "worried",
    ];
    const DEGREES: &[&str] = &[
        "a",
        "and",
        "bit",
        "but",
        "deeply",
        "extremely",
        "feeling",
        "is",
        "little",
        "now",
        "quietly",
        "really",
        "seems",
        "slightly",
        "still",
        "up",
        "very",
        "visibly",
    ];
    let value = plain(draft.value.as_deref()?);
    if draft.kind == StoryFactKind::Life {
        return (!matches!(value.as_str(), "alive" | "dead")).then(|| {
            "For kind life the value is \"alive\" or \"dead\". Use health for injuries, or event for how it happened."
                .into()
        });
    }
    if !matches!(
        draft.kind,
        StoryFactKind::Condition
            | StoryFactKind::Trait
            | StoryFactKind::Health
            | StoryFactKind::Appearance
    ) {
        return None;
    }
    let mut words = value
        .split(' ')
        .filter(|word| !DEGREES.contains(word))
        .peekable();
    words.peek()?;
    (PASSING.contains(&value.as_str()) || words.all(|word| PASSING.contains(&word))).then(|| {
        format!(
            "\"{value}\" passes within a scene. Put it in the prose; record only what later scenes must respect."
        )
    })
}

fn stored(tx: &Connection, number: u32) -> Result<Fact, HistoryStoreError> {
    facts::by_number(tx, number)?
        .ok_or_else(|| HistoryStoreError::InvalidValue(format!("story fact F{number} is missing")))
}

#[allow(clippy::too_many_arguments)]
fn insert(
    tx: &Transaction<'_>,
    new: &NewFact<'_>,
    span: &Span,
    address: &str,
    status: StoryFactStatus,
    disputes: Option<u32>,
    event: &ChangeEvent,
    revision_index: usize,
) -> Result<u32, HistoryStoreError> {
    let draft = new.draft;
    let from_order = match draft.from_order {
        Some(order) => order,
        None => next_order(tx, address, span.from)?,
    };
    let evidence = (!draft.evidence.is_empty())
        .then(|| serde_json::to_string(&draft.evidence))
        .transpose()?;
    let event_id = event.id.0.to_string();
    tx.execute(
        "INSERT INTO story_facts (
            id, address, subject_node_id, kind, object_node_id, value_text, negated,
            holder_node_id, stance, from_scene, from_order, until_scene, stated_scene,
            source, status, disputes, replaces, evidence_json, run_id,
            created_event_id, updated_event_id
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                   ?18, ?19, ?20, ?20)",
        params![
            new.id,
            address,
            draft.subject.as_str(),
            draft.kind.as_str(),
            draft.object.as_ref().map(BibleGraphNodeId::as_str),
            draft.value.as_deref().map(str::trim),
            draft.negated,
            draft.holder.as_ref().map(BibleGraphNodeId::as_str),
            draft.stance.map(StoryFactStance::as_str),
            span.from,
            from_order,
            span.until,
            span.stated,
            new.source.as_str(),
            status.as_str(),
            disputes,
            new.replaces,
            evidence,
            new.origin.map(|origin| origin.run_id.as_str()),
            event_id,
        ],
    )?;
    let number = u32::try_from(tx.last_insert_rowid())
        .map_err(|error| HistoryStoreError::InvalidValue(error.to_string()))?;
    let bible = |id: &BibleGraphNodeId| FieldValue::ObjectRef {
        kind: ObjectKind::BibleNode,
        id: id.as_str().into(),
    };
    let scene = |id: eidetic_core::timeline::node::NodeId| FieldValue::ObjectRef {
        kind: ObjectKind::TimelineNode,
        id: id.0.to_string(),
    };
    let text = |value: &str| FieldValue::Text(value.into());
    let mut revision = ObjectRevision::new(
        ObjectKind::StoryFact,
        &new.id,
        event.id,
        RevisionOperation::Create,
    );
    for (key, value) in [
        ("subject", Some(bible(&draft.subject))),
        ("kind", Some(text(draft.kind.as_str()))),
        ("object", draft.object.as_ref().map(bible)),
        ("value", draft.value.as_deref().map(text)),
        ("negated", Some(FieldValue::Bool(draft.negated))),
        ("holder", draft.holder.as_ref().map(bible)),
        ("stance", draft.stance.map(|stance| text(stance.as_str()))),
        ("from_scene", draft.from_scene.map(scene)),
        ("from_order", Some(FieldValue::Integer(from_order.into()))),
        ("until_scene", draft.until_scene.map(scene)),
        ("stated_scene", draft.stated_scene.map(scene)),
        ("source", Some(text(new.source.as_str()))),
        ("status", Some(text(status.as_str()))),
    ] {
        if value.is_some() {
            revision = revision.with_field(FieldDelta::new(key, None, value));
        }
    }
    history_store::insert_revision_in_transaction(tx, &revision, revision_index)?;
    Ok(number)
}

/// After everything already at this address in the same scene.
fn next_order(
    tx: &Transaction<'_>,
    address: &str,
    from: Option<u32>,
) -> Result<u32, HistoryStoreError> {
    Ok(tx.query_row(
        "SELECT COALESCE(MAX(from_order) + 1, 0) FROM story_facts
         WHERE address = ?1 AND from_scene IS ?2",
        params![address, from],
        |row| row.get(0),
    )?)
}

/// Replace one of the project's facts with the writer's version of it.
pub(crate) fn revise_fact(
    conn: &mut Connection,
    command: &CommandEnvelope<ReviseStoryFactCommand>,
    created_at_ms: u64,
) -> Result<(RecordChangeOutcome, FactOutcome), HistoryStoreError> {
    super::create_schema(conn)?;
    let payload = &command.payload;
    let event = writer_event(
        command.id,
        format!("revise story fact F{}", payload.fact),
        created_at_ms,
    );
    let new = NewFact {
        id: fact_id(command.id, 0),
        draft: &payload.replacement,
        source: StoryFactSource::Writer,
        origin: None,
        replaces: Some(payload.fact),
    };
    let mut decided = None;
    let outcome = history_store::record_change_with(
        conn,
        command,
        "story_memory.revise_fact",
        &event,
        &[],
        |tx| {
            let fact = expect_unchanged(tx, payload.fact, payload.expected_event_id)?;
            set_status(tx, &fact, StoryFactStatus::Retired, None, &event, 0)?;
            let order = StoryOrder::load(tx)?;
            let result = decide(tx, &order, &new, None, &event, 1)?;
            if let FactOutcome::Refused { reason } = &result {
                return Err(HistoryStoreError::InvalidValue(reason.clone()));
            }
            decided = Some(result);
            Ok(())
        },
    )?;
    let decided = match decided {
        Some(decided) => decided,
        None => replayed(conn, &new.id)?,
    };
    Ok((outcome, decided))
}

pub(crate) fn retire_fact(
    conn: &mut Connection,
    command: &CommandEnvelope<RetireStoryFactCommand>,
    created_at_ms: u64,
) -> Result<RecordChangeOutcome, HistoryStoreError> {
    super::create_schema(conn)?;
    let payload = &command.payload;
    let event = writer_event(
        command.id,
        format!("retire story fact F{}", payload.fact),
        created_at_ms,
    );
    history_store::record_change_with(
        conn,
        command,
        "story_memory.retire_fact",
        &event,
        &[],
        |tx| {
            let fact = expect_unchanged(tx, payload.fact, payload.expected_event_id)?;
            set_status(tx, &fact, StoryFactStatus::Retired, None, &event, 0)
        },
    )
}

/// The writer's answer to a fact that disagreed with one of theirs.
pub(crate) fn answer_question(
    conn: &mut Connection,
    command: &CommandEnvelope<AnswerStoryQuestionCommand>,
    created_at_ms: u64,
) -> Result<RecordChangeOutcome, HistoryStoreError> {
    super::create_schema(conn)?;
    let payload = &command.payload;
    let answer = if payload.accept { "accept" } else { "reject" };
    let event = writer_event(
        command.id,
        format!("{answer} story fact F{}", payload.fact),
        created_at_ms,
    );
    history_store::record_change_with(
        conn,
        command,
        "story_memory.answer_question",
        &event,
        &[],
        |tx| {
            let fact = expect_unchanged(tx, payload.fact, payload.expected_event_id)?;
            if fact.status != StoryFactStatus::Question {
                return Err(HistoryStoreError::InvalidValue(format!(
                    "F{} is not waiting for an answer",
                    payload.fact
                )));
            }
            if payload.accept {
                let order = next_order(tx, &fact.address, fact.from_scene)?;
                set_status(tx, &fact, StoryFactStatus::Current, Some(order), &event, 0)
            } else {
                set_status(tx, &fact, StoryFactStatus::Retired, None, &event, 0)
            }
        },
    )
}

fn writer_event(id: CommandId, summary: String, created_at_ms: u64) -> ChangeEvent {
    ChangeEvent::new(id, ChangeEventKind::UserEdit, summary).with_created_at_ms(created_at_ms)
}

fn expect_unchanged(
    tx: &Transaction<'_>,
    number: u32,
    expected: ChangeEventId,
) -> Result<Fact, HistoryStoreError> {
    let fact = stored(tx, number)?;
    if fact.event_id != expected {
        return Err(HistoryStoreError::InvalidValue(format!(
            "F{number} changed since it was read; reload and try again"
        )));
    }
    if fact.status == StoryFactStatus::Retired {
        return Err(HistoryStoreError::InvalidValue(format!(
            "F{number} is already retired"
        )));
    }
    Ok(fact)
}

/// `accepted_order` marks an accepted question, which becomes the writer's own.
fn set_status(
    tx: &Transaction<'_>,
    fact: &Fact,
    status: StoryFactStatus,
    accepted_order: Option<u32>,
    event: &ChangeEvent,
    revision_index: usize,
) -> Result<(), HistoryStoreError> {
    let source = match accepted_order {
        Some(_) => StoryFactSource::Writer,
        None => fact.source,
    };
    let from_order = accepted_order.unwrap_or(fact.from_order);
    tx.execute(
        "UPDATE story_facts SET status = ?2, source = ?3, from_order = ?4, updated_event_id = ?5
         WHERE number = ?1",
        params![
            fact.number,
            status.as_str(),
            source.as_str(),
            from_order,
            event.id.0.to_string()
        ],
    )?;
    let text = |value: &str| Some(FieldValue::Text(value.into()));
    let mut revision = ObjectRevision::new(
        ObjectKind::StoryFact,
        &fact.id,
        event.id,
        RevisionOperation::Update,
    )
    .with_field(FieldDelta::new(
        "status",
        text(fact.status.as_str()),
        text(status.as_str()),
    ));
    if source != fact.source {
        revision = revision.with_field(FieldDelta::new(
            "source",
            text(fact.source.as_str()),
            text(source.as_str()),
        ));
    }
    if from_order != fact.from_order {
        revision = revision.with_field(FieldDelta::new(
            "from_order",
            Some(FieldValue::Integer(fact.from_order.into())),
            Some(FieldValue::Integer(from_order.into())),
        ));
    }
    history_store::insert_revision_in_transaction(tx, &revision, revision_index)
}

pub(crate) fn set_placement(
    conn: &mut Connection,
    command: &CommandEnvelope<SetStoryPlacementCommand>,
    created_at_ms: u64,
) -> Result<RecordChangeOutcome, HistoryStoreError> {
    super::create_schema(conn)?;
    let payload = &command.payload;
    let event = writer_event(
        command.id,
        "place a scene in the story".into(),
        created_at_ms,
    );
    history_store::record_change_with(
        conn,
        command,
        "story_memory.set_placement",
        &event,
        &[],
        |tx| {
            let order = StoryOrder::load(tx)?;
            let find = |node: eidetic_core::timeline::node::NodeId| {
                order.by_node(&node.0.to_string()).ok_or_else(|| {
                    HistoryStoreError::InvalidValue("that scene no longer exists".into())
                })
            };
            let scene = find(payload.scene)?;
            let expected = payload.expected_event_id.map(|id| id.0.to_string());
            if scene.placed_event_id != expected {
                return Err(HistoryStoreError::InvalidValue(format!(
                    "{} was placed again since it was read; reload and try again",
                    scene.label()
                )));
            }
            let placement = match payload.placement {
                None => None,
                Some(StoryPlacement::BeforeStory) => Some(Placement::BeforeStory),
                Some(StoryPlacement::Before { scene }) => {
                    Some(Placement::Before(find(scene)?.number))
                }
                Some(StoryPlacement::After { scene }) => {
                    Some(Placement::After(find(scene)?.number))
                }
            };
            if let Some(placement) = placement {
                refuse_cycle(tx, &order, scene.number, placement)?;
            }
            let words = |placement: Option<Placement>| match placement {
                None => None,
                Some(Placement::Before(_)) => Some("before"),
                Some(Placement::After(_)) => Some("after"),
                Some(Placement::BeforeStory) => Some("before_story"),
            };
            let anchor = placement.and_then(Placement::anchor);
            tx.execute(
                "UPDATE story_scenes SET placement = ?2, anchor = ?3, placed_event_id = ?4
                 WHERE number = ?1",
                params![
                    scene.number,
                    words(placement),
                    anchor,
                    event.id.0.to_string()
                ],
            )?;
            let text = |value: Option<&str>| value.map(|value| FieldValue::Text(value.into()));
            let scene_ref =
                |number: Option<u32>| number.map(|number| FieldValue::Integer(number.into()));
            let revision = ObjectRevision::new(
                ObjectKind::StoryPlacement,
                &scene.node_id,
                event.id,
                RevisionOperation::Update,
            )
            .with_field(FieldDelta::new(
                "placement",
                text(words(scene.placement)),
                text(words(placement)),
            ))
            .with_field(FieldDelta::new(
                "anchor",
                scene_ref(scene.placement.and_then(Placement::anchor)),
                scene_ref(anchor),
            ));
            history_store::insert_revision_in_transaction(tx, &revision, 0)
        },
    )
}

fn refuse_cycle(
    tx: &Transaction<'_>,
    order: &StoryOrder,
    scene: u32,
    placement: Placement,
) -> Result<(), HistoryStoreError> {
    // Read deleted scenes' placements as well: restoring one must be safe.
    let mut statement = tx.prepare_cached(
        "SELECT number, placement, anchor FROM story_scenes WHERE anchor IS NOT NULL",
    )?;
    let placements = statement
        .query_map([], |row| {
            let anchor = row.get(2)?;
            let placement = match row.get::<_, String>(1)?.as_str() {
                "before" => Placement::Before(anchor),
                _ => Placement::After(anchor),
            };
            Ok((row.get(0)?, placement))
        })?
        .collect::<Result<HashMap<u32, Placement>, _>>()?;
    let Some(path) = placement_cycle(&placements, scene, placement) else {
        return Ok(());
    };
    let label = |number: &u32| {
        order
            .get(*number)
            .map_or_else(|| format!("S{number} (deleted)"), |scene| scene.label())
    };
    Err(HistoryStoreError::InvalidValue(if path.len() == 1 {
        format!("{} cannot be placed against itself", label(&scene))
    } else {
        format!(
            "these scenes would each depend on the next: {}. Place one of them against a scene outside the group",
            path.iter()
                .chain(std::iter::once(&scene))
                .map(label)
                .collect::<Vec<_>>()
                .join(" -> ")
        )
    }))
}

/// Remember which facts a scene was written from, replacing its last receipt.
pub(crate) fn record_receipt(
    conn: &mut Connection,
    command: &CommandEnvelope<RecordSceneReceiptCommand>,
    created_at_ms: u64,
) -> Result<RecordChangeOutcome, HistoryStoreError> {
    super::create_schema(conn)?;
    let event = ChangeEvent::new(
        command.id,
        ChangeEventKind::AgentWorkflow,
        "record the facts a scene was written from",
    )
    .with_created_at_ms(created_at_ms);
    history_store::record_change_with(
        conn,
        command,
        "story_memory.record_receipt",
        &event,
        &[],
        |tx| record_receipt_in_transaction(tx, &command.payload, event.id, 0),
    )
}

/// The same, inside the change that saves the scene's text.
pub(crate) fn record_receipt_in_transaction(
    tx: &Transaction<'_>,
    receipt: &RecordSceneReceiptCommand,
    event_id: ChangeEventId,
    revision_index: usize,
) -> Result<(), HistoryStoreError> {
    let node_id = receipt.scene.0.to_string();
    let scene: u32 = tx
        .query_row(
            "SELECT number FROM story_scenes WHERE node_id = ?1",
            [&node_id],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| HistoryStoreError::InvalidValue("that scene does not exist".into()))?;
    let handles = |numbers: &[u32]| {
        (!numbers.is_empty()).then(|| {
            FieldValue::Text(
                numbers
                    .iter()
                    .map(|number| format!("F{number}"))
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
    };
    let before = tx
        .prepare_cached("SELECT fact FROM story_scene_receipts WHERE scene = ?1 ORDER BY fact")?
        .query_map([scene], |row| row.get(0))?
        .collect::<Result<Vec<u32>, _>>()?;
    tx.execute("DELETE FROM story_scene_receipts WHERE scene = ?1", [scene])?;
    tx.execute(
        "INSERT OR IGNORE INTO story_scene_receipts (scene, fact, event_id)
         SELECT ?1, value, ?3 FROM json_each(?2)",
        params![
            scene,
            serde_json::to_string(&receipt.given)?,
            event_id.0.to_string()
        ],
    )?;
    let revision = ObjectRevision::new(
        ObjectKind::StorySceneReceipt,
        node_id,
        event_id,
        RevisionOperation::Update,
    )
    .with_field(FieldDelta::new(
        "given",
        handles(&before),
        handles(&receipt.given),
    ));
    history_store::insert_revision_in_transaction(tx, &revision, revision_index)
}
