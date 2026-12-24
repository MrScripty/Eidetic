//! Canonical generation target custody in existing command/revision history.
use eidetic_core::contracts::*;
use eidetic_core::timeline::node::StoryNode;
use rusqlite::{Connection, OptionalExtension};

use crate::script_scene_layout::{self, SceneLayout};
use crate::{history_store::HistoryStoreError, script_store, timeline_node_store};

pub(crate) fn capture(
    conn: &Connection,
    expected: &StoryNode,
) -> Result<ScriptGenerationTarget, HistoryStoreError> {
    let node = timeline_node_store::load_node_ancestor_stack(conn, expected.id)?
        .into_iter()
        .find(|node| node.id == expected.id)
        .ok_or_else(stale)?;
    if node.locked
        || node.id != expected.id
        || node.parent_id != expected.parent_id
        || node.level != expected.level
        || node.name != expected.name
        || node.time_range != expected.time_range
        || node.content.notes != expected.content.notes
    {
        return Err(stale());
    }
    let target = current(conn, &node)?;
    Ok(target)
}

fn current(
    conn: &Connection,
    node: &StoryNode,
) -> Result<ScriptGenerationTarget, HistoryStoreError> {
    let segment_id = script_scene_layout::segment_id(node.id);
    let block_id = script_scene_layout::generated_block_id(node.id);
    let blocks = script_store::load_blocks(conn, &segment_id)?;
    Ok(ScriptGenerationTarget {
        arc_membership: Some(crate::timeline_arc_membership::capture(conn, node.id)?),
        node_id: node.id,
        start_ms: node.time_range.start_ms,
        end_ms: node.time_range.end_ms,
        notes: node.content.notes.clone(),
        node_revision_event_id: timeline_node_store::latest_node_event(conn, node.id, None)?,
        segment_revision_event_id: row_event(conn, "script_segments", segment_id.as_str())?,
        block_revision_event_id: row_event(conn, "script_blocks", block_id.as_str())?,
        scene: Some(SceneLayout::read(&blocks)?.receipt()?),
    })
}

fn row_event(
    conn: &Connection,
    table: &str,
    id: &str,
) -> Result<Option<ChangeEventId>, HistoryStoreError> {
    // Table names are internal constants, never caller/model input.
    let value = conn
        .query_row(
            &format!("SELECT updated_event_id FROM {table} WHERE id = ?1"),
            [id],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    event(value)
}

fn event(value: Option<String>) -> Result<Option<ChangeEventId>, HistoryStoreError> {
    value
        .map(|value| {
            uuid::Uuid::parse_str(&value)
                .map(ChangeEventId)
                .map_err(|error| HistoryStoreError::InvalidId(error.to_string()))
        })
        .transpose()
}

pub(crate) fn validate_admission(
    conn: &Connection,
    binding: &ScriptGenerationTarget,
) -> Result<(), HistoryStoreError> {
    let node = timeline_node_store::load_node_ancestor_stack(conn, binding.node_id)?
        .into_iter()
        .find(|node| node.id == binding.node_id)
        .ok_or_else(stale)?;
    if node.locked || current(conn, &node)? != *binding {
        return Err(stale());
    }
    Ok(())
}

/// Called after history inserts have acquired the writer lock, before any current
/// state changes. Refusal rolls back command/event/revisions as one transaction.
pub(crate) fn validate(
    conn: &Connection,
    command: &GenerateScriptBlockCommand,
) -> Result<(), HistoryStoreError> {
    let Some(binding) = &command.target_binding else {
        return Ok(());
    };
    let node = timeline_node_store::load_node_ancestor_stack(conn, binding.node_id)?
        .into_iter()
        .find(|node| node.id == binding.node_id)
        .ok_or_else(stale)?;
    let block = &command.block;
    if node.locked
        || current(conn, &node)? != *binding
        || block.document_id.as_str() != "script.document.main"
        || block.source_node_id.as_deref() != Some(binding.node_id.0.to_string().as_str())
        || block.segment_id != script_scene_layout::segment_id(binding.node_id)
        || (block.segment_start_ms, block.segment_end_ms) != (binding.start_ms, binding.end_ms)
    {
        return Err(stale());
    }
    // Gap commands are assembled around the writer's text and name whichever
    // block they fill first. Any other command replaces the generated block
    // outright, which is only safe where the writer owns nothing.
    if command.gap_texts.is_none() {
        if block.block_id != script_scene_layout::generated_block_id(binding.node_id) {
            return Err(stale());
        }
        if binding
            .scene
            .as_ref()
            .is_none_or(|scene| !scene.anchors.is_empty())
        {
            return Err(HistoryStoreError::InvalidValue(
                "generated scene does not account for the text you wrote; nothing was saved".into(),
            ));
        }
    }
    Ok(())
}

fn stale() -> HistoryStoreError {
    HistoryStoreError::InvalidValue(
        "generation target changed; saved screenplay was preserved, generate again from current context".into(),
    )
}

#[cfg(test)]
#[path = "script_generation_target_tests.rs"]
pub(crate) mod tests;
