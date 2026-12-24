//! The writer's answer that a written scene still fits after the story changed.
use std::collections::BTreeSet;

use eidetic_core::contracts::{
    ChangeEvent, ChangeEventId, ChangeEventKind, CommandEnvelope, KeepWrittenSceneCommand,
    ScriptSegmentId,
};
use rusqlite::{Connection, OptionalExtension, params};

use crate::backend_error::BackendError;
use crate::command_service_support::{active_project_path, map_history_error};
use crate::history_store::{self, HistoryStoreError, RecordChangeOutcome};
use crate::state::{AppState, ServerEvent};
use crate::story_memory::impact::StoryImpacts;

/// Keep a scene as it is written. It is offered for review again only when
/// something else changes.
pub async fn keep_written_scene(
    state: &AppState,
    command: CommandEnvelope<KeepWrittenSceneCommand>,
) -> Result<(), BackendError> {
    let path = active_project_path(state)?;
    let outcome = tokio::task::spawn_blocking(move || {
        let mut conn = crate::sqlite::open_write_connection(&path)
            .map_err(|error| BackendError::internal(error.to_string()))?;
        crate::script_store::create_schema(&conn)
            .and_then(|()| keep(&mut conn, &command, crate::story_memory::tools::now_ms()))
            .map_err(map_history_error)
    })
    .await
    .map_err(|error| BackendError::internal(format!("keeping the scene stopped: {error}")))??;
    if outcome == RecordChangeOutcome::Recorded {
        let _ = state.events_tx.send(ServerEvent::ScriptChanged);
    }
    Ok(())
}

pub(crate) fn keep(
    conn: &mut Connection,
    command: &CommandEnvelope<KeepWrittenSceneCommand>,
    created_at_ms: u64,
) -> Result<RecordChangeOutcome, HistoryStoreError> {
    let payload = &command.payload;
    let event = ChangeEvent::new(
        command.id,
        ChangeEventKind::UserEdit,
        "keep a scene as it is written",
    )
    .with_created_at_ms(created_at_ms);
    history_store::record_change_with(conn, command, "script.keep_scene", &event, &[], |tx| {
        let story = StoryImpacts::load(tx)?;
        let impact = crate::script_impact_projection::load_impact_with(
            tx,
            &payload.segment_id,
            story.as_ref(),
        )?;
        let Some(impact) =
            impact.filter(|impact| impact.generation_event_id == payload.generation_event_id)
        else {
            return Err(HistoryStoreError::InvalidValue(
                "this scene was written again since it was read".into(),
            ));
        };
        let mut seen = kept(tx, &payload.segment_id, payload.generation_event_id)?;
        seen.extend(
            impact
                .review_keys
                .into_iter()
                .filter(|key| payload.seen.contains(key)),
        );
        tx.execute(
            "INSERT INTO script_scene_kept (segment_id, generation_event_id, seen_json, event_id)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (segment_id) DO UPDATE SET
                generation_event_id = excluded.generation_event_id,
                seen_json = excluded.seen_json, event_id = excluded.event_id",
            params![
                payload.segment_id.as_str(),
                payload.generation_event_id.0.to_string(),
                serde_json::to_string(&seen)?,
                event.id.0.to_string()
            ],
        )?;
        Ok(())
    })
}

/// Review keys already answered for the text now in the scene.
pub(crate) fn kept(
    conn: &Connection,
    segment: &ScriptSegmentId,
    generation: ChangeEventId,
) -> Result<BTreeSet<String>, HistoryStoreError> {
    let seen: Option<String> = conn
        .prepare_cached(
            "SELECT seen_json FROM script_scene_kept
             WHERE segment_id = ?1 AND generation_event_id = ?2",
        )?
        .query_row(params![segment.as_str(), generation.0.to_string()], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(match seen {
        Some(seen) => serde_json::from_str(&seen)?,
        None => BTreeSet::new(),
    })
}
