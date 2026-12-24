//! Where a scene happens in the story, and which facts it was written from.
use std::collections::HashMap;

use eidetic_core::contracts::*;
use eidetic_core::story::scene_order::{Placement, placement_cycle};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::order::StoryOrder;
use super::record::writer_event;
use crate::history_store::{self, HistoryStoreError, RecordChangeOutcome};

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
