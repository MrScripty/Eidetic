//! Project admission for page editor saves. The project is captured before
//! waiting for its gate, so a queued save can never land in another project.
use eidetic_core::Project;
use eidetic_core::contracts::{CommandEnvelope, ReviseSceneCommand, StartSceneCommand};
use rusqlite::Connection;

use crate::backend_error::BackendError;
use crate::command_service::{ScriptDocumentCommandResponse, map_script_document_error};
use crate::history_store::RecordChangeOutcome;
use crate::script_document_command::ScriptDocumentCommandError;
use crate::script_scene_revise;
use crate::state::{AppState, ServerEvent};
use crate::ydoc::DocCommand;

pub async fn revise_scene(
    state: &AppState,
    command: CommandEnvelope<ReviseSceneCommand>,
) -> Result<ScriptDocumentCommandResponse, BackendError> {
    save(state, Vec::new(), move |conn, _, now| {
        script_scene_revise::apply_revise_scene(conn, &command, now)
    })
    .await
}

pub async fn start_scene(
    state: &AppState,
    command: CommandEnvelope<StartSceneCommand>,
) -> Result<ScriptDocumentCommandResponse, BackendError> {
    let created = vec![command.payload.new_node_id];
    save(state, created, move |conn, project, now| {
        script_scene_revise::apply_start_scene(conn, project, &command, now)
    })
    .await
}

type Saved = (
    RecordChangeOutcome,
    eidetic_core::contracts::ProjectionEnvelope<eidetic_core::contracts::ScriptDocumentProjection>,
);

async fn save(
    state: &AppState,
    created_nodes: Vec<eidetic_core::timeline::node::NodeId>,
    apply: impl FnOnce(&mut Connection, &Project, u64) -> Result<Saved, ScriptDocumentCommandError>
    + Send
    + 'static,
) -> Result<ScriptDocumentCommandResponse, BackendError> {
    let (path, fallback, session_id) = {
        let active = state.project.lock();
        let project = active.as_ref().ok_or_else(BackendError::no_project)?;
        let path = state
            .project_database
            .active_path()
            .ok_or_else(BackendError::no_project)?;
        (path, project.clone(), *state.project_session_id.lock())
    };
    let session = state.project_session_gate.clone().lock_owned().await;
    if *state.project_session_id.lock() != session_id {
        return Err(BackendError::conflict(
            "active project changed before the screenplay was saved",
        ));
    }
    let worker = state.clone();
    crate::state::complete_project_session_work(state, session, async move {
        let project = if created_nodes.is_empty() {
            fallback
        } else {
            crate::persistence::load_project(&path)
                .await
                .map_or(fallback, |(project, _)| project)
        };
        let response = tokio::task::spawn_blocking(move || {
            let mut conn = crate::sqlite::open_write_connection(&path)
                .map_err(|error| BackendError::internal(error.to_string()))?;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
                .ok_or_else(|| BackendError::internal("system clock is invalid"))?;
            let (outcome, projection) =
                apply(&mut conn, &project, now).map_err(map_script_document_error)?;
            Ok::<_, BackendError>(ScriptDocumentCommandResponse {
                outcome,
                projection,
            })
        })
        .await
        .map_err(|error| BackendError::internal(format!("screenplay save failed: {error}")))??;
        if response.outcome == RecordChangeOutcome::Recorded {
            let timeline_changed = !created_nodes.is_empty();
            for node_id in created_nodes {
                worker
                    .doc_tx
                    .send(DocCommand::EnsureNode { node_id })
                    .await
                    .map_err(|_| {
                        BackendError::internal("scene was saved but its notes could not be opened")
                    })?;
            }
            let _ = worker.events_tx.send(ServerEvent::ScriptChanged);
            if timeline_changed {
                let _ = worker.events_tx.send(ServerEvent::TimelineChanged);
                let _ = worker.events_tx.send(ServerEvent::HierarchyChanged);
                worker.trigger_save();
            }
        }
        Ok(response)
    })
    .await
}
