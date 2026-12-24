use eidetic_core::ai::backend::ChildPlan;
use eidetic_server::ai_generation_service::{self, AiGenerateRequest, AiGenerateResponse};
use eidetic_server::ai_service::{
    self, AiConfigUpdate, AiContextPreview, AiGenerateChildrenRequest, AiStatus,
};
use eidetic_server::fill_gaps::{self, FillPreview, FillRequest, FillRun, FillScope};
use eidetic_server::state::{AiConfig, AppState};
use tauri::Manager;
use uuid::Uuid;

use crate::error::CommandError;

#[tauri::command]
pub async fn ai_status(app: tauri::AppHandle) -> AiStatus {
    let state = app.state::<AppState>().inner().clone();
    ai_service::get_ai_status(&state).await
}

#[tauri::command]
pub fn ai_config_update(app: tauri::AppHandle, updates: AiConfigUpdate) -> AiConfig {
    let state = app.state::<AppState>();
    ai_service::update_ai_config(&state, updates)
}

#[tauri::command]
pub async fn ai_context_preview(
    app: tauri::AppHandle,
    node_id: Uuid,
    story_time_ms: Option<u64>,
) -> Result<AiContextPreview, CommandError> {
    let state = app.state::<AppState>().inner().clone();
    ai_service::preview_ai_context_at_story_time(&state, node_id, story_time_ms)
        .await
        .map_err(CommandError::from)
}

#[tauri::command]
pub async fn ai_generate_content(
    app: tauri::AppHandle,
    request: AiGenerateRequest,
) -> Result<AiGenerateResponse, CommandError> {
    let state = app.state::<AppState>().inner().clone();
    ai_generation_service::start_generation(&state, request)
        .await
        .map_err(CommandError::from)
}

#[tauri::command]
pub async fn ai_generate_children(
    app: tauri::AppHandle,
    request: AiGenerateChildrenRequest,
) -> Result<ChildPlan, CommandError> {
    let state = app.state::<AppState>().inner().clone();
    ai_service::generate_children(&state, request)
        .await
        .map_err(CommandError::from)
}

#[tauri::command]
pub fn ai_config(app: tauri::AppHandle) -> AiConfig {
    ai_service::ai_config(&app.state::<AppState>())
}

#[tauri::command]
pub async fn ai_fill_preview(
    app: tauri::AppHandle,
    request: FillScope,
) -> Result<FillPreview, CommandError> {
    let state = app.state::<AppState>().inner().clone();
    fill_gaps::preview_fill(&state, request)
        .await
        .map_err(CommandError::from)
}

#[tauri::command]
pub async fn ai_fill_start(
    app: tauri::AppHandle,
    request: FillRequest,
) -> Result<FillRun, CommandError> {
    let state = app.state::<AppState>().inner().clone();
    fill_gaps::start_fill(&state, request)
        .await
        .map_err(CommandError::from)
}

#[tauri::command]
pub async fn ai_fill_stop(app: tauri::AppHandle) -> Option<FillRun> {
    let state = app.state::<AppState>().inner().clone();
    fill_gaps::stop_fill(&state).await
}

#[tauri::command]
pub fn ai_fill_status(app: tauri::AppHandle) -> Option<FillRun> {
    fill_gaps::fill_status(&app.state::<AppState>())
}
