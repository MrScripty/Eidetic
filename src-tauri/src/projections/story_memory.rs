//! What the story holds true, as the writer reads it.
use eidetic_core::contracts::{
    SceneStatementsProjection, StoryQuestionListProjection, StoryTouchedScene,
};
use eidetic_core::timeline::node::NodeId;
use eidetic_server::state::AppState;
use eidetic_server::story_memory::service;
use tauri::Manager;
use uuid::Uuid;

use crate::error::CommandError;

#[tauri::command]
pub async fn projection_story_questions(
    app: tauri::AppHandle,
) -> Result<StoryQuestionListProjection, CommandError> {
    let state = app.state::<AppState>().inner().clone();
    service::question_list(&state)
        .await
        .map_err(CommandError::from)
}

#[tauri::command]
pub async fn projection_scene_statements(
    app: tauri::AppHandle,
    node_id: Uuid,
) -> Result<SceneStatementsProjection, CommandError> {
    let state = app.state::<AppState>().inner().clone();
    service::scene_statements(&state, NodeId(node_id))
        .await
        .map_err(CommandError::from)
}

#[tauri::command]
pub async fn projection_story_touched_scenes(
    app: tauri::AppHandle,
    fact: u32,
) -> Result<Vec<StoryTouchedScene>, CommandError> {
    let state = app.state::<AppState>().inner().clone();
    service::touched_scenes(&state, fact)
        .await
        .map_err(CommandError::from)
}
