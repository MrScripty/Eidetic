use std::path::PathBuf;

use eidetic_core::ai::backend::ChildPlanListProjection;
use eidetic_core::contracts::{
    BibleGraphNodeId, BibleGraphNodeListProjection, BibleGraphSchemaListProjection,
    BibleNodeDetailProjection, BibleReferenceProposalListProjection, ChangeReviewProjection,
    ObjectKind, ProjectionEnvelope, PropagationProposalListProjection, ScriptDocumentId,
    ScriptDocumentProjection, SelectedNodeEditorProjection, StoryArcListProjection,
    StoryArcProgressionProjection, TimelineRenderProjection,
    builtin_bible_graph_schema_list_projection,
};
use eidetic_core::story::progression::analyze_all_arcs;
use eidetic_core::timeline::Timeline;
use eidetic_core::timeline::node::NodeId;
use serde::Deserialize;

use crate::backend_error::BackendError;
use crate::bible_graph_store;
use crate::child_plan_projection_store;
use crate::child_plan_store::ChildPlanStoreError;
use crate::history_store::{self, HistoryStoreError};
use crate::propagation_proposal_store::{self, PropagationProposalStoreError};
use crate::script_store;
use crate::semantic_proposal_store::{self, SemanticProposalStoreError};
use crate::state::AppState;
use crate::story_arc_store;
use crate::timeline_node_store;

pub use crate::projection_service_semantic_dependency::{
    SemanticDependencyProjectionRequest, semantic_dependency_projection,
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectFieldProjectionRequest {
    pub object_kind: ObjectKind,
    pub object_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptDocumentProjectionRequest {
    pub document_id: ScriptDocumentId,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BibleGraphNodeProjectionRequest {
    pub node_id: BibleGraphNodeId,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectedNodeEditorProjectionRequest {
    pub node_id: Option<NodeId>,
}

pub async fn object_field_projection(
    state: &AppState,
    request: ObjectFieldProjectionRequest,
) -> Result<serde_json::Value, BackendError> {
    if request.object_id.trim().is_empty() {
        return Err(BackendError::bad_request("object_id is required"));
    }

    let path = active_project_path(state)?;
    tokio::task::spawn_blocking(move || {
        load_object_field_projection_value_at_path(path, request.object_kind, request.object_id)
    })
    .await
    .map_err(|error| {
        BackendError::internal(format!("object field projection task failed: {error}"))
    })?
}

pub async fn script_document_projection(
    state: &AppState,
    request: ScriptDocumentProjectionRequest,
) -> Result<ProjectionEnvelope<ScriptDocumentProjection>, BackendError> {
    let path = active_project_path(state)?;
    tokio::task::spawn_blocking(move || {
        load_script_document_projection_at_path(path, request.document_id)
    })
    .await
    .map_err(|error| {
        BackendError::internal(format!("script document projection task failed: {error}"))
    })?
}

pub async fn bible_graph_node_projection(
    state: &AppState,
    request: BibleGraphNodeProjectionRequest,
) -> Result<ProjectionEnvelope<BibleNodeDetailProjection>, BackendError> {
    let path = active_project_path(state)?;
    tokio::task::spawn_blocking(move || load_bible_node_projection_at_path(path, request.node_id))
        .await
        .map_err(|error| {
            BackendError::internal(format!("bible graph projection task failed: {error}"))
        })?
}

pub async fn bible_graph_node_list_projection(
    state: &AppState,
) -> Result<ProjectionEnvelope<BibleGraphNodeListProjection>, BackendError> {
    let path = active_project_path(state)?;
    tokio::task::spawn_blocking(move || load_bible_node_list_projection_at_path(path))
        .await
        .map_err(|error| {
            BackendError::internal(format!("bible graph node list task failed: {error}"))
        })?
}

pub fn bible_graph_schema_list_projection(
    state: &AppState,
) -> Result<ProjectionEnvelope<BibleGraphSchemaListProjection>, BackendError> {
    let _ = active_project_path(state)?;
    Ok(builtin_bible_graph_schema_list_projection())
}

pub async fn bible_reference_proposal_list_projection(
    state: &AppState,
) -> Result<ProjectionEnvelope<BibleReferenceProposalListProjection>, BackendError> {
    let path = active_project_path(state)?;
    tokio::task::spawn_blocking(move || load_bible_reference_proposal_list_at_path(path))
        .await
        .map_err(|error| {
            BackendError::internal(format!("semantic proposal projection task failed: {error}"))
        })?
}

pub async fn propagation_proposal_list_projection(
    state: &AppState,
) -> Result<ProjectionEnvelope<PropagationProposalListProjection>, BackendError> {
    let path = active_project_path(state)?;
    tokio::task::spawn_blocking(move || load_propagation_proposal_list_at_path(path))
        .await
        .map_err(|error| {
            BackendError::internal(format!(
                "propagation proposal projection task failed: {error}"
            ))
        })?
}

pub async fn child_plan_list_projection(
    state: &AppState,
) -> Result<ProjectionEnvelope<ChildPlanListProjection>, BackendError> {
    let path = active_project_path(state)?;
    tokio::task::spawn_blocking(move || load_child_plan_list_projection_at_path(path))
        .await
        .map_err(|error| {
            BackendError::internal(format!("child plan projection task failed: {error}"))
        })?
}

pub async fn story_arc_list_projection(
    state: &AppState,
) -> Result<ProjectionEnvelope<StoryArcListProjection>, BackendError> {
    let path = active_project_path(state)?;
    tokio::task::spawn_blocking(move || load_story_arc_list_projection_at_path(path))
        .await
        .map_err(|error| {
            BackendError::internal(format!("story arc list projection task failed: {error}"))
        })?
}

pub async fn story_arc_progression_projection(
    state: &AppState,
) -> Result<ProjectionEnvelope<StoryArcProgressionProjection>, BackendError> {
    let path = active_project_path(state)?;
    let arcs = tokio::task::spawn_blocking(move || load_story_arcs_at_path(path))
        .await
        .map_err(|error| {
            BackendError::internal(format!("story arc progression task failed: {error}"))
        })??;
    let guard = state.project.lock();
    let Some(project) = guard.as_ref() else {
        return Err(BackendError::no_project());
    };
    let mut projection_project = project.clone();
    projection_project.arcs = arcs;

    Ok(ProjectionEnvelope::initial(
        StoryArcProgressionProjection::new(analyze_all_arcs(&projection_project)),
    ))
}

pub async fn change_review_projection(
    state: &AppState,
) -> Result<ProjectionEnvelope<ChangeReviewProjection>, BackendError> {
    let path = active_project_path(state)?;
    tokio::task::spawn_blocking(move || load_change_review_projection_at_path(path))
        .await
        .map_err(|error| {
            BackendError::internal(format!("change review projection task failed: {error}"))
        })?
}

pub async fn timeline_render_projection(
    state: &AppState,
) -> Result<ProjectionEnvelope<TimelineRenderProjection>, BackendError> {
    let path = active_project_path(state)?;
    let selected_node_id = *state.selected_timeline_node_id.lock();
    let (project, _) = crate::persistence::load_project(&path)
        .await
        .map_err(BackendError::internal)?;
    tokio::task::spawn_blocking(move || {
        let conn = crate::sqlite::open_write_connection(&path)
            .map_err(|e| BackendError::internal(e.to_string()))?;
        let mut projection = TimelineRenderProjection::from_timeline(&project.timeline);
        projection.selected_node_id = selected_node_id;
        crate::timeline_affect_overlay::apply_timeline_affect_overlays(
            &conn,
            &project.timeline,
            &mut projection,
        )
        .map_err(map_history_error)?;
        Ok(ProjectionEnvelope::initial(projection))
    })
    .await
    .map_err(|error| {
        BackendError::internal(format!("timeline render projection task failed: {error}"))
    })?
}

pub async fn selected_node_editor_projection(
    state: &AppState,
    request: SelectedNodeEditorProjectionRequest,
) -> Result<ProjectionEnvelope<SelectedNodeEditorProjection>, BackendError> {
    let path = active_project_path(state)?;
    let (project, _) = crate::persistence::load_project(&path)
        .await
        .map_err(BackendError::internal)?;
    let fallback_timeline = project.timeline;
    tokio::task::spawn_blocking(move || {
        load_selected_node_editor_at_path(path, fallback_timeline, request.node_id)
    })
    .await
    .map_err(|error| {
        BackendError::internal(format!("selected node projection task failed: {error}"))
    })?
}

pub(crate) fn active_project_path(state: &AppState) -> Result<PathBuf, BackendError> {
    if state.project.lock().is_none() {
        return Err(BackendError::no_project());
    }
    state
        .project_database
        .active_path()
        .ok_or_else(BackendError::no_project)
}

fn load_object_field_projection_value_at_path(
    path: PathBuf,
    object_kind: ObjectKind,
    object_id: String,
) -> Result<serde_json::Value, BackendError> {
    let conn = crate::sqlite::open_write_connection(&path)
        .map_err(|e| BackendError::internal(e.to_string()))?;
    history_store::create_schema(&conn).map_err(map_history_error)?;
    let projection = crate::revision_projection::load_object_field_projection_envelope(
        &conn,
        object_kind,
        &object_id,
    )
    .map_err(map_history_error)?;
    serde_json::to_value(projection).map_err(|e| BackendError::internal(e.to_string()))
}

fn load_bible_node_projection_at_path(
    path: PathBuf,
    node_id: BibleGraphNodeId,
) -> Result<ProjectionEnvelope<BibleNodeDetailProjection>, BackendError> {
    let conn = crate::sqlite::open_write_connection(&path)
        .map_err(|e| BackendError::internal(e.to_string()))?;
    bible_graph_store::create_schema(&conn).map_err(map_history_error)?;
    bible_graph_store::load_node_detail_projection_envelope(&conn, &node_id)
        .map_err(map_history_error)?
        .ok_or_else(|| BackendError::not_found("bible graph node not found"))
}

fn load_bible_node_list_projection_at_path(
    path: PathBuf,
) -> Result<ProjectionEnvelope<BibleGraphNodeListProjection>, BackendError> {
    let conn = crate::sqlite::open_write_connection(&path)
        .map_err(|e| BackendError::internal(e.to_string()))?;
    bible_graph_store::create_schema(&conn).map_err(map_history_error)?;
    bible_graph_store::load_node_list_projection_envelope(&conn).map_err(map_history_error)
}

fn load_bible_reference_proposal_list_at_path(
    path: PathBuf,
) -> Result<ProjectionEnvelope<BibleReferenceProposalListProjection>, BackendError> {
    let conn = crate::sqlite::open_write_connection(&path)
        .map_err(|e| BackendError::internal(e.to_string()))?;
    semantic_proposal_store::load_bible_reference_proposal_list_projection(&conn)
        .map_err(map_semantic_proposal_error)
}

fn load_propagation_proposal_list_at_path(
    path: PathBuf,
) -> Result<ProjectionEnvelope<PropagationProposalListProjection>, BackendError> {
    let conn = crate::sqlite::open_write_connection(&path)
        .map_err(|e| BackendError::internal(e.to_string()))?;
    propagation_proposal_store::load_propagation_proposal_list_projection(&conn)
        .map_err(map_propagation_proposal_error)
}

fn load_child_plan_list_projection_at_path(
    path: PathBuf,
) -> Result<ProjectionEnvelope<ChildPlanListProjection>, BackendError> {
    let conn = crate::sqlite::open_write_connection(&path)
        .map_err(|e| BackendError::internal(e.to_string()))?;
    child_plan_projection_store::load_child_plan_list_projection(&conn)
        .map_err(map_child_plan_error)
}

fn load_script_document_projection_at_path(
    path: PathBuf,
    document_id: ScriptDocumentId,
) -> Result<ProjectionEnvelope<ScriptDocumentProjection>, BackendError> {
    let conn = crate::sqlite::open_write_connection(&path)
        .map_err(|e| BackendError::internal(e.to_string()))?;
    script_store::create_schema(&conn).map_err(map_history_error)?;
    script_store::load_document_projection_envelope(&conn, &document_id)
        .map_err(map_history_error)?
        .map_or_else(|| empty_script_document(&conn, document_id), Ok)
}

/// A project nobody has written in yet has an empty script, which is not a
/// failure. Its document is created by the first save.
fn empty_script_document(
    conn: &rusqlite::Connection,
    document_id: ScriptDocumentId,
) -> Result<ProjectionEnvelope<ScriptDocumentProjection>, BackendError> {
    let title = conn
        .query_row("SELECT name FROM project WHERE id = 1", [], |row| {
            row.get(0)
        })
        .map_err(|error| BackendError::internal(error.to_string()))?;
    Ok(ProjectionEnvelope::initial(ScriptDocumentProjection {
        document: eidetic_core::contracts::ScriptDocument {
            id: document_id,
            title,
            sort_order: 0,
        },
        segments: Vec::new(),
    }))
}

fn load_story_arc_list_projection_at_path(
    path: PathBuf,
) -> Result<ProjectionEnvelope<StoryArcListProjection>, BackendError> {
    let conn = crate::sqlite::open_write_connection(&path)
        .map_err(|e| BackendError::internal(e.to_string()))?;
    story_arc_store::create_schema(&conn).map_err(map_history_error)?;
    story_arc_store::load_arc_list_projection_envelope(&conn).map_err(map_history_error)
}

fn load_story_arcs_at_path(
    path: PathBuf,
) -> Result<Vec<eidetic_core::story::arc::StoryArc>, BackendError> {
    let conn = crate::sqlite::open_write_connection(&path)
        .map_err(|e| BackendError::internal(e.to_string()))?;
    story_arc_store::create_schema(&conn).map_err(map_history_error)?;
    story_arc_store::load_arcs(&conn).map_err(map_history_error)
}

fn load_change_review_projection_at_path(
    path: PathBuf,
) -> Result<ProjectionEnvelope<ChangeReviewProjection>, BackendError> {
    let conn = crate::sqlite::open_write_connection(&path)
        .map_err(|e| BackendError::internal(e.to_string()))?;
    crate::change_review_projection::load_change_review_projection_envelope(&conn)
        .map_err(map_history_error)
}

fn load_selected_node_editor_at_path(
    path: PathBuf,
    fallback_timeline: Timeline,
    node_id: Option<NodeId>,
) -> Result<ProjectionEnvelope<SelectedNodeEditorProjection>, BackendError> {
    let mut conn = crate::sqlite::open_write_connection(&path)
        .map_err(|e| BackendError::internal(e.to_string()))?;
    history_store::create_schema(&conn).map_err(map_history_error)?;
    let tx = conn
        .transaction()
        .map_err(|e| BackendError::internal(e.to_string()))?;
    let mut timeline = fallback_timeline;
    let nodes = timeline_node_store::load_nodes(&tx).map_err(map_history_error)?;
    let node_summary = history_store::load_revision_summary_for_kind(&tx, ObjectKind::TimelineNode)
        .map_err(map_history_error)?;
    let canonical_node_ids = nodes.iter().map(|node| node.id).collect::<Vec<_>>();
    if node_summary.revision_count > 0 || !nodes.is_empty() {
        timeline.nodes = nodes;
        timeline.node_arcs = timeline_node_store::load_node_arcs(&tx).map_err(map_history_error)?;
    }

    let mut projection = SelectedNodeEditorProjection::from_timeline(&timeline, node_id)
        .ok_or_else(|| BackendError::not_found("timeline node not found"))?;

    if let Some(node) = projection
        .node
        .as_mut()
        .filter(|node| canonical_node_ids.contains(&node.node_id))
    {
        node.order_read = Some(
            crate::timeline_sibling_order::capture(&tx, node.node_id).map_err(map_history_error)?,
        );
        node.arc_read = Some(
            crate::timeline_arc_membership::capture(&tx, node.node_id)
                .map_err(map_history_error)?,
        );
        node.notes_read = Some(
            crate::timeline_notes_lineage::capture(&tx, node.node_id).map_err(map_history_error)?,
        );
        node.name_read = Some(eidetic_core::contracts::TimelineNodeNameRead {
            name: node.name.clone(),
            revision_event_id: timeline_node_store::latest_name_event(&tx, node.node_id, None)
                .map_err(map_history_error)?,
        });
        node.range_read = Some(eidetic_core::contracts::TimelineNodeRangeRead {
            start_ms: node.start_ms,
            end_ms: node.end_ms,
            node_revision_event_id: timeline_node_store::latest_node_event(&tx, node.node_id, None)
                .map_err(map_history_error)?,
        });
    }
    tx.commit()
        .map_err(|e| BackendError::internal(e.to_string()))?;
    Ok(ProjectionEnvelope::initial(projection))
}

pub(crate) fn map_history_error(error: HistoryStoreError) -> BackendError {
    match error {
        HistoryStoreError::InvalidValue(message) => BackendError::conflict(message),
        HistoryStoreError::InvalidId(message) => BackendError::bad_request(message),
        HistoryStoreError::MissingColumn(message) => BackendError::internal(message),
        HistoryStoreError::Sqlite(error) => BackendError::internal(error.to_string()),
        HistoryStoreError::Json(error) => BackendError::bad_request(error.to_string()),
    }
}

fn map_semantic_proposal_error(error: SemanticProposalStoreError) -> BackendError {
    match error {
        SemanticProposalStoreError::InvalidCommand(message) => BackendError::bad_request(message),
        SemanticProposalStoreError::NotFound(message) => BackendError::not_found(message),
        SemanticProposalStoreError::History(error) => map_history_error(error),
        SemanticProposalStoreError::Sqlite(error) => BackendError::internal(error.to_string()),
    }
}

fn map_propagation_proposal_error(error: PropagationProposalStoreError) -> BackendError {
    match error {
        PropagationProposalStoreError::InvalidCommand(message) => {
            BackendError::bad_request(message)
        }
        PropagationProposalStoreError::NotFound(message) => BackendError::not_found(message),
        PropagationProposalStoreError::History(error) => map_history_error(error),
        PropagationProposalStoreError::Sqlite(error) => BackendError::internal(error.to_string()),
        PropagationProposalStoreError::Json(error) => BackendError::bad_request(error.to_string()),
        PropagationProposalStoreError::Contract(error) => {
            BackendError::bad_request(error.to_string())
        }
        PropagationProposalStoreError::BibleGraphContract(error) => {
            BackendError::bad_request(error.to_string())
        }
        PropagationProposalStoreError::BibleGraphCommand(error) => {
            BackendError::bad_request(error.to_string())
        }
        PropagationProposalStoreError::ScriptContract(error) => {
            BackendError::bad_request(error.to_string())
        }
        PropagationProposalStoreError::SemanticDependencyContract(error) => {
            BackendError::bad_request(error.to_string())
        }
        PropagationProposalStoreError::Target(error) => {
            BackendError::bad_request(error.to_string())
        }
        PropagationProposalStoreError::ScriptDocumentCommand(error) => {
            BackendError::bad_request(error.to_string())
        }
    }
}

fn map_child_plan_error(error: ChildPlanStoreError) -> BackendError {
    match error {
        ChildPlanStoreError::InvalidCommand(message) => BackendError::bad_request(message),
        ChildPlanStoreError::NotFound(message) => BackendError::not_found(message),
        ChildPlanStoreError::History(error) => map_history_error(error),
        ChildPlanStoreError::Sqlite(error) => BackendError::internal(error.to_string()),
    }
}
