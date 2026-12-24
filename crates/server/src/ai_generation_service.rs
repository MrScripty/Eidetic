use std::path::{Path, PathBuf};

use eidetic_core::ai::backend::GenerateRequest;
use eidetic_core::ai::prompt::build_generate_request;
use eidetic_core::timeline::node::{ContentStatus, NodeId};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::ai_generation_runtime::{
    announce_problem, mark_node_generating, run_generation, set_project_node_status,
};
use crate::ai_service::{active_sqlite_project, attach_ai_generation_context_at_story_time};
use crate::backend_error::BackendError;
use crate::generation_problem::{GenerationProblem, GenerationProblemKind};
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

/// Task names, so that closing a project can stop its generations.
const ONE: &str = "ai-generation";
pub(crate) const SEVERAL: &str = "ai-generation-fill";

/// Stop every generation of the open project because it is being replaced.
/// Returns the nodes it put back.
pub(crate) async fn stop_generations(state: &AppState) -> Vec<(NodeId, ContentStatus)> {
    let restored = stop_writing(
        state,
        "Generation stopped because the project was closed or saved under a new name.",
    )
    .await;
    // The next project has no runs yet.
    state.fill.lock().take();
    restored
}

/// Stop every generation and put its nodes back to what their saved text
/// supports. The caller holds the session gate, so nothing is half saved: a run
/// is stopped either before its scene is saved or after.
pub(crate) async fn stop_writing(state: &AppState, why: &str) -> Vec<(NodeId, ContentStatus)> {
    state.task_supervisor.stop_named(&[ONE, SEVERAL]).await;
    let stopped = std::mem::take(&mut *state.generating.lock());
    let restored = match state.project_database.active_path() {
        Some(path) if !stopped.is_empty() => restore_interrupted(path).await,
        _ => Vec::new(),
    };
    for (node_id, status) in &restored {
        set_project_node_status(state, *node_id, *status);
    }
    let problem = GenerationProblem::new(GenerationProblemKind::Stopped, why);
    for node_id in stopped {
        announce_problem(state, node_id, &problem);
        let _ = state.events_tx.send(ServerEvent::NodeUpdated { node_id });
    }
    crate::fill_gaps::run_was_stopped(state);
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
    if crate::fill_gaps::is_running(state) {
        return Err(busy().into());
    }
    let (request, project_path) =
        prepare(state, NodeId(body.node_id), body.story_time_ms, session_id).await?;

    let state_clone = state.clone();
    let node_uuid = body.node_id;
    state.task_supervisor.spawn(ONE, async move {
        // How it ended has been announced.
        let _ = run_generation(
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

fn busy() -> GenerationProblem {
    GenerationProblem::new(
        GenerationProblemKind::Busy,
        "generation already in progress",
    )
}

/// Admit and write one node, and wait for its end. The kind of a failure says
/// whether going on to the next one makes sense.
pub(crate) async fn write_node(
    state: &AppState,
    node_id: NodeId,
    retrieval_scope: Uuid,
    session_id: Uuid,
) -> Result<(), GenerationProblem> {
    let (request, project_path) = match prepare(state, node_id, None, session_id).await {
        Ok(prepared) => prepared,
        Err(error) => {
            let problem = GenerationProblem::from(error);
            announce_problem(state, node_id.0, &problem);
            return Err(problem);
        }
    };
    run_generation(
        state.clone(),
        project_path,
        node_id.0,
        request,
        retrieval_scope,
        session_id,
    )
    .await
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
        return Err(GenerationProblem::new(GenerationProblemKind::Locked, "node is locked").into());
    }
    let no_notes = node.content.notes.trim().is_empty();
    let prose = crate::scene_prompt::writes_prose(node.level);
    if no_notes && !prose {
        return Err(GenerationProblem::new(
            GenerationProblemKind::NothingToGoOn,
            "node has no notes",
        )
        .into());
    }
    if state.generating.lock().contains(&node_id.0) {
        return Err(busy().into());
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
        return Err(GenerationProblem::new(
            GenerationProblemKind::NothingToGoOn,
            format!(
                "There is nothing to go on yet. Write a line in this {level} or a note about it, then generate."
            ),
        )
        .into());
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
            .map_err(|error| BackendError::from(GenerationProblem::from(error)))
    })
    .await
    .map_err(|error| BackendError::internal(error.to_string()))??;
    if !state.generating.lock().insert(node_uuid) {
        return Err(busy().into());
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
