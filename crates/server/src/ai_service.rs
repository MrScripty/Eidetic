use std::path::PathBuf;

use eidetic_core::Project;
use eidetic_core::ai::backend::GenerateRequest;
use eidetic_core::ai::prompt::build_generate_request;
use eidetic_core::contracts::{
    AffectProjection, AffectTarget, BibleGraphNodeId, ProjectionEnvelope,
};
use eidetic_core::timeline::node::NodeId;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[cfg(test)]
#[path = "manual_script_workflow_tests.rs"]
mod manual_script_workflow_tests;

pub use crate::child_plan_generation::generate_children;

use crate::ai_backends::Backend;
use crate::backend_error::BackendError;
use crate::history_store::HistoryStoreError;
use crate::prompt_format::build_chat_prompt;
use crate::state::{AiConfig, AppState, BackendType, ServedContext};
use crate::story_memory::read::{Memory, ReadError};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiStatus {
    pub backend: BackendType,
    pub model: String,
    pub connected: bool,
    pub message: Option<String>,
    pub error: Option<String>,
    /// What the server says its context holds, when it says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<usize>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct AiConfigUpdate {
    pub backend_type: Option<BackendType>,
    pub model: Option<String>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<usize>,
    pub context_tokens: Option<usize>,
    pub context_from_model: Option<bool>,
    pub plan_scenes: Option<bool>,
    pub base_url: Option<String>,
    pub api_key: Option<Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiContextPreview {
    pub system: String,
    pub user: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AiGenerateChildrenRequest {
    pub node_id: Uuid,
    #[serde(default)]
    pub story_time_ms: Option<u64>,
}

/// The longest a scene waits to learn how much the model holds.
const SERVED_CONTEXT_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Learn how much the model holds before a scene is fitted to it. A local server
/// may have been started again with another size since the last look.
pub(crate) async fn read_served_context(state: &AppState) {
    let config = state.ai_config.lock().clone();
    let known = state
        .served_context
        .lock()
        .as_ref()
        .is_some_and(|served| served.source == ServedContext::source_of(&config));
    if !config.context_from_model || (known && config.backend_type != BackendType::LlamaCpp) {
        return;
    }
    // A server that is slow to say keeps the size it last gave.
    let status = tokio::time::timeout(SERVED_CONTEXT_WAIT, get_ai_status(state)).await;
    if status.is_ok_and(|status| !status.connected) {
        // An old size would hide that the server is gone.
        *state.served_context.lock() = None;
    }
}

pub async fn get_ai_status(state: &AppState) -> AiStatus {
    let config = state.ai_config.lock().clone();
    let backend = Backend::from_config(&config);

    match backend.health_check(&config).await {
        Ok(status) => {
            if status.connected {
                *state.served_context.lock() = status.context_tokens.map(|tokens| ServedContext {
                    source: ServedContext::source_of(&config),
                    tokens,
                });
            }
            AiStatus {
                backend: config.backend_type,
                model: display_model(&config, &status.model),
                connected: status.connected,
                message: Some(status.message),
                error: None,
                context_tokens: status.context_tokens,
            }
        }
        Err(error) => AiStatus {
            backend: config.backend_type,
            model: config.model,
            connected: false,
            message: None,
            error: Some(error.to_string()),
            context_tokens: None,
        },
    }
}

/// The settings in use.
pub fn ai_config(state: &AppState) -> AiConfig {
    state.ai_config.lock().clone()
}

pub async fn preview_ai_context(
    state: &AppState,
    node_uuid: Uuid,
) -> Result<AiContextPreview, BackendError> {
    preview_ai_context_at_story_time(state, node_uuid, None).await
}

pub async fn preview_ai_context_at_story_time(
    state: &AppState,
    node_uuid: Uuid,
    story_time_ms: Option<u64>,
) -> Result<AiContextPreview, BackendError> {
    let node_id = NodeId(node_uuid);
    let (project, project_path) = active_sqlite_project(state).await?;
    let mut request = build_generate_request(&project, node_id)
        .map_err(|error| BackendError::BadRequest(error.to_string()))?;
    attach_ai_generation_context_at_story_time(&mut request, project_path, node_id, story_time_ms)
        .await?;
    let budget = crate::scene_prompt::budget(&state.writing_config());
    let prompt = if crate::scene_prompt::writes_prose(request.target_node.level) {
        // A scene too large to send is still worth looking at.
        crate::scene_prompt::fit(&mut request, budget)
            .unwrap_or_else(|_| build_chat_prompt(&request))
    } else {
        build_chat_prompt(&request)
    };

    Ok(AiContextPreview {
        system: prompt.system,
        user: prompt.user,
    })
}

pub fn update_ai_config(state: &AppState, update: AiConfigUpdate) -> AiConfig {
    let mut config = state.ai_config.lock();
    if let Some(backend_type) = update.backend_type {
        config.backend_type = backend_type;
    }
    if let Some(model) = update.model {
        config.model = model;
    }
    if let Some(temperature) = update.temperature {
        config.temperature = temperature;
    }
    if let Some(max_tokens) = update.max_tokens {
        config.max_tokens = max_tokens;
    }
    if let Some(context_tokens) = update.context_tokens {
        config.context_tokens = context_tokens;
    }
    if let Some(context_from_model) = update.context_from_model {
        config.context_from_model = context_from_model;
    }
    if let Some(plan_scenes) = update.plan_scenes {
        config.plan_scenes = plan_scenes;
    }
    if let Some(base_url) = update.base_url {
        config.base_url = base_url;
    }
    if let Some(api_key) = update.api_key {
        config.api_key = api_key.filter(|value| !value.is_empty());
    }
    config.clone()
}

pub(crate) async fn active_sqlite_project(
    state: &AppState,
) -> Result<(Project, PathBuf), BackendError> {
    let Some(project_path) = state.project_database.active_path() else {
        return Err(BackendError::NotFound("no project loaded".to_string()));
    };
    if state.project.lock().is_none() {
        return Err(BackendError::NotFound("no project loaded".to_string()));
    }
    let (project, _) = crate::persistence::load_project(&project_path)
        .await
        .map_err(BackendError::Internal)?;
    Ok((project, project_path))
}

/// At the time the scene itself plays.
#[cfg(test)]
pub(crate) async fn attach_ai_generation_context(
    request: &mut GenerateRequest,
    path: PathBuf,
    node_id: NodeId,
) -> Result<(), BackendError> {
    attach_ai_generation_context_at_story_time(request, path, node_id, None).await
}

/// Add everything saved that the prompt draws on, with a receipt for each part.
/// A scene or beat gets its story memory brief and the bible entries it
/// involves; an outline gets the wider bible.
pub(crate) async fn attach_ai_generation_context_at_story_time(
    request: &mut GenerateRequest,
    path: PathBuf,
    node_id: NodeId,
    story_time_ms: Option<u64>,
) -> Result<(), BackendError> {
    let capture_path = path.clone();
    let mut captured = request.clone();
    *request = tokio::task::spawn_blocking(move || {
        let conn = crate::sqlite::open_write_connection(&capture_path)
            .map_err(|error| BackendError::internal(error.to_string()))?;
        crate::story_memory::create_schema(&conn)
            .and_then(|()| crate::script_store::create_schema(&conn))
            .and_then(|()| crate::bible_graph_store::create_schema(&conn))
            .map_err(|error| BackendError::internal(error.to_string()))?;
        let tx = conn
            .unchecked_transaction()
            .map_err(|error| BackendError::internal(error.to_string()))?;
        capture_context(&tx, &mut captured, node_id, story_time_ms)?;
        tx.commit()
            .map_err(|error| BackendError::internal(error.to_string()))?;
        Ok::<_, BackendError>(captured)
    })
    .await
    .map_err(|error| BackendError::internal(format!("script context task failed: {error}")))??;
    request.affect_context = Some(load_ai_affect_projection(path, node_id).await?);
    Ok(())
}

/// One snapshot for the whole prompt, so its parts cannot disagree.
fn capture_context(
    tx: &rusqlite::Connection,
    request: &mut GenerateRequest,
    node_id: NodeId,
    story_time_ms: Option<u64>,
) -> Result<(), BackendError> {
    let internal = |error: HistoryStoreError| BackendError::internal(error.to_string());
    let stale = |error: HistoryStoreError| BackendError::bad_request(error.to_string());
    let range = request.target_node.time_range;
    let prose = crate::scene_prompt::writes_prose(request.target_node.level);
    let target =
        crate::script_generation_target::capture(tx, &request.target_node).map_err(stale)?;
    request.ancestor_notes_inputs = Some(
        crate::ancestor_notes_lineage::capture_generation(tx, node_id, &request.ancestor_chain)
            .map_err(stale)?,
    );
    let mut blocks =
        crate::ai_script_context::load_script_context(tx, node_id, range.start_ms, range.end_ms)
            .map_err(internal)?;
    let anchors = target
        .scene
        .as_ref()
        .map(|scene| scene.anchors.clone())
        .unwrap_or_default();
    if prose || !anchors.is_empty() {
        // The draft being replaced is not supplied, so it is not recorded
        // as consumed evidence either.
        let segment = crate::script_scene_layout::segment_id(node_id);
        blocks.retain(|block| {
            block.segment_id != segment
                || anchors
                    .iter()
                    .any(|anchor| anchor.block_id == block.block_id)
        });
    }
    request.user_written_anchors = anchors;
    request.script_context_scope = Some(
        crate::script_context_scope::capture(tx, node_id, range.start_ms, range.end_ms, &blocks)
            .map_err(internal)?,
    );
    crate::ai_script_context::attach_script_context(request, blocks);
    let (arcs, arc_inputs) = crate::story_arc_lineage::capture(tx, node_id, &[]).map_err(stale)?;
    request.arc_description_applicability = Some(
        crate::arc_description_applicability::capture(tx, node_id, &arc_inputs).map_err(stale)?,
    );
    request.tagged_arcs = arcs;
    request.arc_inputs = Some(arc_inputs);
    request.generation_target = Some(target);

    let entries = if prose {
        capture_brief(tx, request, node_id)?
    } else {
        None
    };
    // The brief names scenes of its own, so titles come after it.
    let supplied_titles = crate::timeline_title_lineage::supplied_titles(request).map_err(stale)?;
    request.timeline_title_inputs = Some(
        crate::timeline_title_lineage::capture_generation(tx, &supplied_titles).map_err(stale)?,
    );
    let bible = match entries {
        Some((entries, named)) => crate::ai_context_projection::load_scene_bible_context(
            tx,
            node_id,
            &entries,
            &named,
            story_time_ms,
        ),
        None => crate::ai_context_projection::load_ai_bible_context_projection(
            tx,
            node_id,
            story_time_ms,
        ),
    }
    .map_err(internal)?;
    let inputs = crate::bible_field_lineage::capture(tx, &bible.payload).map_err(internal)?;
    request.bible_context_scope =
        Some(crate::bible_context_scope::capture(tx, node_id, &inputs).map_err(internal)?);
    request.bible_inputs = Some(inputs);
    request.bible_node_name_inputs =
        Some(crate::bible_node_name_lineage::capture(tx, &bible.payload).map_err(internal)?);
    request.bible_relationship_inputs =
        Some(crate::bible_relationship_lineage::capture(tx, &bible.payload).map_err(internal)?);
    request.bible_context = Some(bible);
    Ok(())
}

type NamedEntries = (Vec<BibleGraphNodeId>, Vec<BibleGraphNodeId>);

/// The scene's story memory brief, and the bible entries it involves and names.
fn capture_brief(
    tx: &rusqlite::Connection,
    request: &mut GenerateRequest,
    node_id: NodeId,
) -> Result<Option<NamedEntries>, BackendError> {
    let failed = |error: ReadError| match error {
        ReadError::Caller(message) => BackendError::bad_request(message),
        ReadError::Store(error) => BackendError::internal(error.to_string()),
    };
    let memory = Memory::load(tx).map_err(|error| failed(error.into()))?;
    let Some(scene) = memory
        .scene_of_node(&node_id.0.to_string())
        .map_err(failed)?
    else {
        return Ok(None);
    };
    let (brief, named) = memory.prose_brief(scene, node_id).map_err(failed)?;
    // The brief already says what happens in the scenes either side.
    request
        .siblings
        .retain(|sibling| !brief.scene_titles.iter().any(|(id, _)| *id == sibling.id));
    let entries = brief.reliance.entries.clone();
    request.story_brief = Some(brief);
    Ok(Some((entries, named)))
}

pub(crate) async fn load_ai_affect_projection(
    path: PathBuf,
    node_id: NodeId,
) -> Result<ProjectionEnvelope<AffectProjection>, BackendError> {
    tokio::task::spawn_blocking(move || {
        let conn = crate::sqlite::open_write_connection(&path).map_err(|error| {
            BackendError::Internal(format!("open AI affect context database failed: {error}"))
        })?;
        crate::affect_store::load_affect_projection(&conn, AffectTarget::TimelineNode { node_id })
            .map_err(|error| BackendError::Internal(error.to_string()))
    })
    .await
    .map_err(|error| {
        BackendError::Internal(format!("AI affect context projection task failed: {error}"))
    })?
}

fn display_model(config: &AiConfig, detected_model: &str) -> String {
    if config.model.eq_ignore_ascii_case("auto") || config.model.is_empty() {
        if detected_model.is_empty() {
            "auto".to_string()
        } else {
            detected_model.to_string()
        }
    } else {
        config.model.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AiConfigUpdate, AiGenerateChildrenRequest, display_model, generate_children,
        preview_ai_context, update_ai_config,
    };
    use crate::state::{AiConfig, AppState, BackendType};
    use eidetic_core::Template;
    use eidetic_core::timeline::node::ContentStatus;
    use uuid::Uuid;

    #[test]
    fn display_model_uses_detected_model_for_auto_config() {
        let config = AiConfig {
            model: "auto".to_string(),
            ..AiConfig::default()
        };

        assert_eq!(display_model(&config, "served-model"), "served-model");
    }

    #[tokio::test]
    async fn update_ai_config_applies_sparse_updates_and_filters_blank_key() {
        let state = AppState::new().await;

        let config = update_ai_config(
            &state,
            AiConfigUpdate {
                backend_type: Some(BackendType::OpenRouter),
                model: Some("open-model".to_string()),
                temperature: Some(0.2),
                max_tokens: Some(1024),
                context_tokens: Some(8192),
                context_from_model: Some(false),
                plan_scenes: Some(false),
                base_url: Some("https://example.test/v1".to_string()),
                api_key: Some(Some(String::new())),
            },
        );

        assert_eq!(config.backend_type, BackendType::OpenRouter);
        assert_eq!(config.model, "open-model");
        assert_eq!(config.temperature, 0.2);
        assert_eq!(config.max_tokens, 1024);
        assert_eq!(config.context_tokens, 8192);
        assert!(!config.plan_scenes && !config.context_from_model);
        assert_eq!(config.base_url, "https://example.test/v1");
        assert_eq!(config.api_key, None);
    }

    #[tokio::test]
    async fn generate_children_requires_loaded_project() {
        let state = AppState::new().await;

        let error = generate_children(
            &state,
            AiGenerateChildrenRequest {
                node_id: Uuid::new_v4(),
                story_time_ms: None,
            },
        )
        .await
        .expect_err("missing project");

        assert_eq!(error.message(), "no project loaded");
    }

    #[tokio::test]
    async fn preview_ai_context_hydrates_story_arcs_from_sqlite_when_project_mirror_is_stale() {
        let path =
            std::env::temp_dir().join(format!("eidetic-ai-service-context-{}.db", Uuid::new_v4()));
        let state = AppState::new().await;
        let mut project = Template::MultiCam.build_project("AI Context Test");
        let node_arc = project.timeline.node_arcs[0].clone();
        let node = project
            .timeline
            .node_mut(node_arc.node_id)
            .expect("tagged node");
        node.content.notes = "SQLite-only rain argument".to_string();
        node.content.status = ContentStatus::NotesOnly;
        let arc_name = project
            .arcs
            .iter()
            .find(|arc| arc.id == node_arc.arc_id)
            .expect("tagged arc")
            .name
            .clone();
        crate::persistence::save_project(&project, &path, None)
            .await
            .expect("seed project database");
        project.arcs.clear();
        let node = project
            .timeline
            .node_mut(node_arc.node_id)
            .expect("tagged node");
        node.content.notes.clear();
        node.content.status = ContentStatus::Empty;
        *state.project.lock() = Some(project);
        *state.project_path.lock() = Some(path.clone());

        let preview = preview_ai_context(&state, node_arc.node_id.0)
            .await
            .expect("preview");

        assert!(preview.user.contains(&arc_name));
        assert!(preview.user.contains("SQLite-only rain argument"));

        let _ = std::fs::remove_file(path);
    }
}
