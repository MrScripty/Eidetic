//! What one generated scene does to story memory, in the change that saves its
//! text. The same code runs as a rehearsal while the scene is being planned, so
//! the model is told exactly what saving would do, and nothing is kept.
use eidetic_core::contracts::*;
use eidetic_core::timeline::node::NodeId;
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use uuid::Uuid;

use super::facts::{self, Fact, Select};
use super::order::{Scene, StoryOrder};
use super::record::{FactOutcome, NewFact, decide, fact_id, says_the_same, set_status, stored};
use super::render::{fact_line, statement};
use crate::history_store::{self, HistoryStoreError};

fn refused(message: impl Into<String>) -> HistoryStoreError {
    HistoryStoreError::InvalidValue(message.into())
}

pub(crate) fn stamp(fact: &Fact) -> StoryFactStamp {
    StoryFactStamp {
        fact: fact.number,
        event_id: fact.event_id,
    }
}

/// Every fact about the scene's people and things that holds as it begins or
/// starts in it, by number.
pub(crate) fn relied_on(
    conn: &Connection,
    order: &StoryOrder,
    scene: u32,
    entries: &[String],
) -> Result<Vec<Fact>, HistoryStoreError> {
    let at = order.rank(scene).unwrap_or_default();
    let mut known = facts::current(conn, order, at, &Select::About(entries))?;
    known.extend(facts::starting_in(conn, scene)?);
    known.sort_by_key(|fact| fact.number);
    known.dedup_by_key(|fact| fact.number);
    Ok(known)
}

/// Refuse a late answer whose facts have moved on. Facts that only start in a
/// later scene are left out: they cannot make this scene false.
fn refuse_if_stale(
    conn: &Connection,
    order: &StoryOrder,
    scene: u32,
    reliance: &StoryReliance,
) -> Result<(), HistoryStoreError> {
    let changed = |what: String| {
        Err(refused(format!(
            "The story changed while this was being written: {what}. Nothing was saved and your screenplay is unchanged. Generate again to use the change."
        )))
    };
    let entries: Vec<String> = reliance
        .entries
        .iter()
        .map(|entry| entry.as_str().to_owned())
        .collect();
    let now = relied_on(conn, order, scene, &entries)?;
    if let Some(new) = now
        .iter()
        .find(|fact| !reliance.about_entries.contains(&stamp(fact)))
    {
        return changed(format!("now {}", fact_line(new)));
    }
    for old in &reliance.about_entries {
        if !now.iter().any(|fact| fact.number == old.fact) {
            return changed(match facts::by_number(conn, old.fact)? {
                Some(fact) => format!("no longer {}", fact_line(&fact)),
                None => format!("F{} is gone", old.fact),
            });
        }
    }
    for old in &reliance.looked_up {
        let fact = facts::by_number(conn, old.fact)?;
        if !fact.as_ref().is_some_and(|fact| {
            fact.event_id == old.event_id && fact.status == StoryFactStatus::Current
        }) {
            return changed(fact.map_or_else(
                || format!("F{} is gone", old.fact),
                |fact| format!("{} was changed", fact_line(&fact)),
            ));
        }
    }
    Ok(())
}

/// The same check before the prose is asked for, so a late change does not
/// cost a whole scene.
pub(crate) fn check_reliance(
    conn: &Connection,
    scene: NodeId,
    reliance: &StoryReliance,
) -> Result<(), HistoryStoreError> {
    let order = StoryOrder::load(conn)?;
    refuse_if_stale(conn, &order, number_of(&order, scene)?, reliance)
}

fn number_of(order: &StoryOrder, scene: NodeId) -> Result<u32, HistoryStoreError> {
    order
        .by_node(&scene.0.to_string())
        .map(|scene| scene.number)
        .ok_or_else(|| refused("the scene being written no longer exists"))
}

/// A plan as saving it now would leave it.
pub(crate) struct Decided {
    /// One for each fact, then one for each question, in the order planned.
    pub outcomes: Vec<FactOutcome>,
    /// Facts the draft being replaced stated, and this plan does not.
    pub retires: Vec<Fact>,
}

/// Writes the plan inside the caller's change. `first_index` is the caller's
/// next free revision index.
struct Writer<'a, 'tx> {
    tx: &'a Transaction<'tx>,
    event: &'a ChangeEvent,
    node: String,
    index: usize,
}

impl Writer<'_, '_> {
    fn next(&mut self) -> usize {
        self.index += 1;
        self.index - 1
    }

    /// The replaced text no longer states this fact. It is retired only when no
    /// other saved scene or beat states it and it is still the AI's: a fact the
    /// writer accepted has become theirs.
    fn withdraw(&mut self, order: &StoryOrder, number: u32) -> Result<(), HistoryStoreError> {
        let fact = stored(self.tx, number)?;
        let dropped = self.tx.execute(
            "DELETE FROM story_fact_statements WHERE node_id = ?1 AND fact = ?2",
            params![self.node, number],
        )?;
        if dropped == 0 || fact.source != StoryFactSource::Ai {
            return Ok(());
        }
        let Some(stated) = self.stated_elsewhere(order, number)? else {
            let index = self.next();
            return match fact.status {
                StoryFactStatus::Retired => Ok(()),
                _ => set_status(
                    self.tx,
                    &fact,
                    StoryFactStatus::Retired,
                    None,
                    self.event,
                    index,
                ),
            };
        };
        if fact.stated_scene == Some(stated.number) {
            return Ok(());
        }
        // Still true from where it started, and now said only later.
        self.tx.execute(
            "UPDATE story_facts SET stated_scene = ?2, updated_event_id = ?3 WHERE number = ?1",
            params![number, stated.number, self.event.id.0.to_string()],
        )?;
        let scene = |node_id: &str| FieldValue::ObjectRef {
            kind: ObjectKind::TimelineNode,
            id: node_id.to_owned(),
        };
        let before = fact.stated_scene.and_then(|scene| order.get(scene));
        let revision = ObjectRevision::new(
            ObjectKind::StoryFact,
            &fact.id,
            self.event.id,
            RevisionOperation::Update,
        )
        .with_field(FieldDelta::new(
            "stated_scene",
            before.map(|before| scene(&before.node_id)),
            Some(scene(&stated.node_id)),
        ));
        let index = self.next();
        history_store::insert_revision_in_transaction(self.tx, &revision, index)
    }

    /// The first scene in the story whose saved text also states a fact.
    fn stated_elsewhere<'o>(
        &self,
        order: &'o StoryOrder,
        number: u32,
    ) -> Result<Option<&'o Scene>, HistoryStoreError> {
        let scenes = self
            .tx
            .prepare_cached(
                "SELECT CASE n.level WHEN 'Beat' THEN n.parent_id ELSE n.id END
                 FROM story_fact_statements t JOIN nodes n ON n.id = t.node_id
                 WHERE t.fact = ?1 AND t.node_id <> ?2",
            )?
            .query_map(params![number, self.node], |row| {
                row.get::<_, Option<String>>(0)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(scenes
            .iter()
            .flatten()
            .filter_map(|scene| order.by_node(scene))
            .min_by_key(|scene| order.rank(scene.number)))
    }

    fn record(
        &mut self,
        order: &StoryOrder,
        run_id: &str,
        drafts: &[&StoryFactDraft],
    ) -> Result<Vec<FactOutcome>, HistoryStoreError> {
        let origin = StoryFactOrigin {
            run_id: run_id.to_owned(),
            turn: 0,
            call: 0,
        };
        let mut outcomes = Vec::with_capacity(drafts.len());
        for (place, draft) in drafts.iter().enumerate() {
            let new = NewFact {
                id: fact_id(self.event.command_id, place),
                draft,
                source: StoryFactSource::Ai,
                origin: Some(&origin),
                replaces: None,
            };
            let index = self.next();
            let outcome = decide(self.tx, order, &new, None, self.event, index)?;
            if let FactOutcome::Saved { fact, .. }
            | FactOutcome::AlreadyKnown { fact }
            | FactOutcome::AskedWriter { fact, .. } = &outcome
                && fact.source == StoryFactSource::Ai
                && fact.status != StoryFactStatus::Retired
            {
                self.tx.execute(
                    "INSERT OR IGNORE INTO story_fact_statements (node_id, fact, event_id)
                     VALUES (?1, ?2, ?3)",
                    params![self.node, fact.number, self.event.id.0.to_string()],
                )?;
            }
            outcomes.push(outcome);
        }
        Ok(outcomes)
    }
}

/// Save a generated scene's side of story memory with its text. Any error
/// undoes both.
pub(crate) fn save_in_transaction(
    tx: &Transaction<'_>,
    node: NodeId,
    memory: &SceneMemoryInput,
    event: &ChangeEvent,
    first_index: usize,
) -> Result<(), HistoryStoreError> {
    let order = StoryOrder::load(tx)?;
    let scene = number_of(&order, memory.scene)?;
    refuse_if_stale(tx, &order, scene, &memory.reliance)?;
    let mut writer = Writer {
        tx,
        event,
        node: node.0.to_string(),
        index: first_index,
    };
    if let Some(plan) = &memory.plan {
        for number in &plan.retires {
            writer.withdraw(&order, *number)?;
        }
        let drafts: Vec<&StoryFactDraft> = plan.facts.iter().chain(&plan.questions).collect();
        let outcomes = writer.record(&order, &plan.run_id, &drafts)?;
        // The prose was told which of these are true. If that is no longer so,
        // the prose is wrong as well.
        for (place, outcome) in outcomes.iter().enumerate() {
            let as_planned = match outcome {
                FactOutcome::Saved { .. } | FactOutcome::AlreadyKnown { .. } => {
                    place < plan.facts.len()
                }
                FactOutcome::AskedWriter { .. } => place >= plan.facts.len(),
                FactOutcome::Refused { .. } => false,
            };
            if !as_planned {
                return Err(refused(
                    "The story changed while this was being written, and a fact this scene settles no longer fits. Nothing was saved and your screenplay is unchanged. Generate again to use the change.",
                ));
            }
        }
    }
    // A receipt belongs to a scene. Writing one beat leaves what the scene's
    // other beats were written from in place.
    let mut given = memory.given.clone();
    if node != memory.scene {
        let earlier = tx
            .prepare_cached("SELECT fact FROM story_scene_receipts WHERE scene = ?1")?
            .query_map([scene], |row| row.get(0))?
            .collect::<Result<Vec<u32>, _>>()?;
        given.extend(earlier);
    }
    given.sort_unstable();
    given.dedup();
    let receipt = RecordSceneReceiptCommand {
        scene: memory.scene,
        given,
    };
    let index = writer.next();
    super::scenes::record_receipt_in_transaction(tx, &receipt, event.id, index)
}

/// Do what saving would do, look at the story as it would then be, and undo it.
pub(crate) fn rehearse<T>(
    conn: &mut Connection,
    node: NodeId,
    run_id: &str,
    drafts: &[StoryFactDraft],
    look: impl FnOnce(&Transaction<'_>, &Decided) -> Result<T, HistoryStoreError>,
) -> Result<T, HistoryStoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let event = rehearsal_event(&tx)?;
    let order = StoryOrder::load(&tx)?;
    let mut writer = Writer {
        tx: &tx,
        event: &event,
        node: node.0.to_string(),
        index: 0,
    };
    let old = facts::stated_by(&tx, &writer.node)?;
    let (restated, mut retires): (Vec<&Fact>, Vec<&Fact>) = old
        .iter()
        .partition(|fact| drafts.iter().any(|draft| restates(fact, draft, &order)));
    for fact in &retires {
        writer.withdraw(&order, fact.number)?;
    }
    let all: Vec<&StoryFactDraft> = drafts.iter().collect();
    let outcomes = writer.record(&order, run_id, &all)?;
    // Said again, and yet no longer what holds: the writer has since settled it.
    for fact in restated {
        let kept = outcomes.iter().any(|outcome| match outcome {
            FactOutcome::AlreadyKnown { fact: known }
            | FactOutcome::AskedWriter { fact: known, .. } => known.number == fact.number,
            _ => false,
        });
        if !kept {
            writer.withdraw(&order, fact.number)?;
            retires.push(fact);
        }
    }
    let decided = Decided {
        outcomes,
        retires: retires.into_iter().cloned().collect(),
    };
    let result = look(&tx, &decided);
    tx.rollback()?;
    result
}

fn restates(fact: &Fact, draft: &StoryFactDraft, order: &StoryOrder) -> bool {
    let from = draft
        .from_scene
        .and_then(|scene| order.by_node(&scene.0.to_string()))
        .map(|scene| scene.number);
    fact.kind == draft.kind
        && fact.from_scene == from
        && fact.stance == draft.stance
        && fact.holder.as_ref().map(|holder| holder.node_id.as_str())
            == draft.holder.as_ref().map(BibleGraphNodeId::as_str)
        && says_the_same(fact, draft)
}

/// Stored facts must name a change, so a rehearsal makes one and loses it.
fn rehearsal_event(tx: &Transaction<'_>) -> Result<ChangeEvent, HistoryStoreError> {
    let event = ChangeEvent::new(
        CommandId(Uuid::new_v4()),
        ChangeEventKind::AgentWorkflow,
        "rehearse a scene plan",
    );
    tx.execute(
        "INSERT INTO commands (id, payload_type, payload_json, created_at_ms)
         VALUES (?1, 'story_memory.rehearsal', '{}', 0)",
        [event.command_id.0.to_string()],
    )?;
    tx.execute(
        "INSERT INTO change_events (id, command_id, kind, summary, created_at_ms)
         VALUES (?1, ?2, 'agent_workflow', ?3, 0)",
        params![
            event.id.0.to_string(),
            event.command_id.0.to_string(),
            event.summary
        ],
    )?;
    Ok(event)
}

/// What the prose is told to make true, and what it must leave out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlannedScene {
    pub plan: ScenePlan,
    pub settles: Vec<String>,
    pub leave_out: Vec<String>,
    /// Bible entries those lines name.
    pub entries: Vec<String>,
}

/// `complete` says the model finished. A plan cut short may not have reached
/// what the old draft said, so it only replaces facts it has a new value for.
pub(crate) fn planned_scene(
    run_id: &str,
    drafts: &[StoryFactDraft],
    decided: &Decided,
    complete: bool,
) -> PlannedScene {
    let replaced = |old: &&Fact| {
        complete
            || decided.outcomes.iter().any(|outcome| {
                matches!(outcome, FactOutcome::Saved { fact, .. } if fact.address == old.address)
            })
    };
    let mut planned = PlannedScene {
        plan: ScenePlan {
            run_id: run_id.to_owned(),
            facts: Vec::new(),
            questions: Vec::new(),
            retires: decided
                .retires
                .iter()
                .filter(replaced)
                .map(|fact| fact.number)
                .collect(),
        },
        settles: Vec::new(),
        leave_out: Vec::new(),
        entries: Vec::new(),
    };
    for (draft, outcome) in drafts.iter().zip(&decided.outcomes) {
        let shown: Vec<&Fact> = match outcome {
            FactOutcome::Saved { fact, .. } | FactOutcome::AlreadyKnown { fact } => {
                planned.plan.facts.push(draft.clone());
                planned.settles.push(statement(fact));
                vec![fact]
            }
            FactOutcome::AskedWriter { fact, against } => {
                planned.plan.questions.push(draft.clone());
                planned.leave_out.push(format!(
                    "{} - the writer has {}",
                    statement(fact),
                    fact_line(against)
                ));
                vec![fact, against]
            }
            FactOutcome::Refused { .. } => continue,
        };
        for named in shown.into_iter().flat_map(Fact::named) {
            if !planned.entries.contains(&named.node_id) {
                planned.entries.push(named.node_id.clone());
            }
        }
    }
    planned
}
