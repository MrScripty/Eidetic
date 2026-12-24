use std::path::{Path, PathBuf};

use eidetic_core::ai::backend::GenerateRequest;
use eidetic_core::ai::prompt::build_generate_request;
use eidetic_core::timeline::node::{ContentStatus, NodeId};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::ai_generation_runtime::{mark_node_generating, run_generation, set_project_node_status};
use crate::ai_service::{active_sqlite_project, attach_ai_generation_context_at_story_time};
use crate::backend_error::BackendError;
use crate::state::{AppState, ServerEvent};

#[derive(Debug, Clone, Deserialize)]
pub struct AiGenerateRequest {
    pub node_id: Uuid,
    #[serde(default)]
    pub story_time_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AiGenerateResponse {
    pub status: String,
    pub node_id: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AiGenerateBatchRequest {
    pub parent_node_id: Uuid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AiGenerateBatchResponse {
    pub status: String,
    pub parent_node_id: String,
    pub child_count: usize,
}

/// Task names, so that closing a project can stop its generations.
const ONE: &str = "ai-generation";
const BATCH: &str = "ai-generation-batch";

/// Stop every generation of the open project and put its nodes back to what
/// their saved text supports. The caller holds the session gate, so nothing is
/// half saved: a run is stopped either before its scene is saved or after.
/// Returns the nodes it put back.
pub(crate) async fn stop_generations(state: &AppState) -> Vec<(NodeId, ContentStatus)> {
    state.task_supervisor.stop_named(&[ONE, BATCH]).await;
    let stopped = std::mem::take(&mut *state.generating.lock());
    let restored = match state.project_database.active_path() {
        Some(path) if !stopped.is_empty() => restore_interrupted(path).await,
        _ => Vec::new(),
    };
    for (node_id, status) in &restored {
        set_project_node_status(state, *node_id, *status);
    }
    for node_id in stopped {
        let _ = state.events_tx.send(ServerEvent::GenerationError {
            node_id,
            error: "Generation stopped because the project was closed or saved under a new name."
                .into(),
        });
        let _ = state.events_tx.send(ServerEvent::NodeUpdated { node_id });
    }
    restored
}

/// Restore nodes left marked as generating by a run that never finished.
pub(crate) async fn restore_interrupted(path: PathBuf) -> Vec<(NodeId, ContentStatus)> {
    let restored = tokio::task::spawn_blocking(move || {
        let mut conn = crate::sqlite::open_write_connection(&path)?;
        crate::timeline_node_store::restore_interrupted_nodes(&mut conn)
    })
    .await;
    match restored {
        Ok(Ok(restored)) => restored,
        other => {
            tracing::warn!("Failed to restore interrupted generations: {other:?}");
            Vec::new()
        }
    }
}

pub async fn start_generation(
    state: &AppState,
    body: AiGenerateRequest,
) -> Result<AiGenerateResponse, BackendError> {
    // Capture before any project-snapshot await. A replacement during admission
    // may conservatively disable retrieval, never rebind an old request.
    let retrieval_scope = state.vector_store.lock().scope();
    let session_id = *state.project_session_id.lock();
    let (request, project_path) =
        prepare(state, NodeId(body.node_id), body.story_time_ms, session_id).await?;

    let state_clone = state.clone();
    let node_uuid = body.node_id;
    state.task_supervisor.spawn(ONE, async move {
        run_generation(
            state_clone,
            project_path,
            node_uuid,
            request,
            retrieval_scope,
            session_id,
        )
        .await;
    });

    Ok(AiGenerateResponse {
        status: "started".to_string(),
        node_id: body.node_id.to_string(),
    })
}

pub async fn start_generation_batch(
    state: &AppState,
    body: AiGenerateBatchRequest,
) -> Result<AiGenerateBatchResponse, BackendError> {
    let retrieval_scope = state.vector_store.lock().scope();
    let session_id = *state.project_session_id.lock();
    let parent_id = NodeId(body.parent_node_id);
    let child_ids: Vec<Uuid> = {
        let (project, project_path) = active_sqlite_project(state).await?;
        let children: Vec<Uuid> = project
            .timeline
            .children_of(parent_id)
            .iter()
            .map(|node| node.id.0)
            .collect();
        in_story_order(project_path, children).await?
    };

    if child_ids.is_empty() {
        return Err(BackendError::bad_request("no children found for this node"));
    }

    let child_count = child_ids.len();
    let state_clone = state.clone();
    state.task_supervisor.spawn(BATCH, async move {
        for child_uuid in &child_ids {
            generate_child_in_batch(
                state_clone.clone(),
                *child_uuid,
                retrieval_scope,
                session_id,
            )
            .await;
        }
    });

    Ok(AiGenerateBatchResponse {
        status: "started".to_string(),
        parent_node_id: body.parent_node_id.to_string(),
        child_count,
    })
}

/// Scenes in the order they happen, so each is written from what the ones before
/// it settled. Anything else keeps its place on the timeline.
async fn in_story_order(path: PathBuf, mut nodes: Vec<Uuid>) -> Result<Vec<Uuid>, BackendError> {
    tokio::task::spawn_blocking(move || {
        let conn = crate::sqlite::open_write_connection(&path)?;
        crate::story_memory::create_schema(&conn)?;
        let order = crate::story_memory::StoryOrder::load(&conn)?;
        nodes.sort_by_key(|node| {
            order
                .by_node(&node.to_string())
                .and_then(|scene| order.rank(scene.number))
        });
        Ok(nodes)
    })
    .await
    .map_err(|error| BackendError::internal(error.to_string()))?
    .map_err(|error: crate::history_store::HistoryStoreError| {
        BackendError::internal(error.to_string())
    })
}

async fn generate_child_in_batch(
    state: AppState,
    child_uuid: Uuid,
    retrieval_scope: Uuid,
    session_id: Uuid,
) {
    let child_id = NodeId(child_uuid);
    // The writer may lock or delete a node while the ones before it are written.
    if let Ok((project, _)) = active_sqlite_project(&state).await
        && project
            .timeline
            .node(child_id)
            .map_or(true, |node| node.locked)
    {
        return;
    }
    let (request, project_path) = match prepare(&state, child_id, None, session_id).await {
        Ok(prepared) => prepared,
        Err(error) => {
            let _ = state.events_tx.send(ServerEvent::GenerationError {
                node_id: child_uuid,
                error: error.message().to_string(),
            });
            return;
        }
    };
    run_generation(
        state,
        project_path,
        child_uuid,
        request,
        retrieval_scope,
        session_id,
    )
    .await;
}

/// Everything up to the first model call: check the node, ask about what
/// contradicts, read the context once, and mark the node as being written.
async fn prepare(
    state: &AppState,
    node_id: NodeId,
    story_time_ms: Option<u64>,
    session_id: Uuid,
) -> Result<(GenerateRequest, PathBuf), BackendError> {
    let (project, path) = active_sqlite_project(state).await?;
    let node = project
        .timeline
        .node(node_id)
        .map_err(|_| BackendError::not_found(format!("node not found: {}", node_id.0)))?;
    if node.locked {
        return Err(BackendError::bad_request("node is locked"));
    }
    let no_notes = node.content.notes.trim().is_empty();
    let prose = crate::scene_prompt::writes_prose(node.level);
    if no_notes && !prose {
        return Err(BackendError::bad_request("node has no notes"));
    }
    if state.generating.lock().contains(&node_id.0) {
        return Err(BackendError::conflict("generation already in progress"));
    }
    let level = node.level.label().to_lowercase();
    let mut request = build_generate_request(&project, node_id)
        .map_err(|error| BackendError::bad_request(error.to_string()))?;
    if prose {
        ask_about_contradictions(state, &path, node_id, session_id).await;
    }
    attach_ai_generation_context_at_story_time(&mut request, path.clone(), node_id, story_time_ms)
        .await?;
    if no_notes && request.user_written_anchors.is_empty() {
        return Err(BackendError::bad_request(format!(
            "There is nothing to go on yet. Write a line in this {level} or a note about it, then generate."
        )));
    }
    admit_generation(state, &path, &request, session_id, node_id.0).await?;
    mark_node_generating(state, path.clone(), node_id, node_id.0).await;
    Ok((request, path))
}

/// Raise what code alone can see: the writer's notes or lines for this scene
/// against a known fact. The questions then show in the scene's own prompt.
/// Failing to ask never stops a generation.
async fn ask_about_contradictions(
    state: &AppState,
    path: &Path,
    node_id: NodeId,
    session_id: Uuid,
) {
    let _session = state.project_session_gate.clone().lock_owned().await;
    if *state.project_session_id.lock() != session_id {
        return;
    }
    let path = path.to_path_buf();
    let asked = tokio::task::spawn_blocking(move || {
        let mut conn = crate::sqlite::open_write_connection(&path)?;
        crate::story_memory::contradictions::raise(
            &mut conn,
            node_id,
            crate::story_memory::tools::now_ms(),
        )
    })
    .await;
    match asked {
        Ok(Ok(0)) => {}
        Ok(Ok(_)) => {
            let _ = state.events_tx.send(ServerEvent::BibleChanged);
        }
        other => tracing::warn!("Could not check a scene for contradictions: {other:?}"),
    }
}

async fn admit_generation(
    state: &AppState,
    path: &Path,
    request: &GenerateRequest,
    session_id: Uuid,
    node_uuid: Uuid,
) -> Result<(), BackendError> {
    let _session = state.project_session_gate.clone().lock_owned().await;
    if state.project_database.active_path().as_deref() != Some(path)
        || *state.project_session_id.lock() != session_id
    {
        return Err(BackendError::conflict("generation project session changed"));
    }
    let binding = request
        .generation_target
        .clone()
        .ok_or_else(|| BackendError::internal("generation target custody missing"))?;
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let conn = crate::sqlite::open_write_connection(&path)
            .map_err(|error| BackendError::internal(error.to_string()))?;
        crate::script_generation_target::validate_admission(&conn, &binding)
            .map_err(|error| BackendError::conflict(error.to_string()))
    })
    .await
    .map_err(|error| BackendError::internal(error.to_string()))??;
    if !state.generating.lock().insert(node_uuid) {
        return Err(BackendError::conflict("generation already in progress"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{AiGenerateRequest, start_generation};
    use crate::state::AppState;
    use uuid::Uuid;

    #[tokio::test]
    async fn start_generation_requires_loaded_project() {
        let state = AppState::new().await;

        let error = start_generation(
            &state,
            AiGenerateRequest {
                node_id: Uuid::new_v4(),
                story_time_ms: None,
            },
        )
        .await
        .expect_err("missing project");

        assert_eq!(error.message(), "no project loaded");
    }
}
