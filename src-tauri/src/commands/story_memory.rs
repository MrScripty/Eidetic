//! The writer's answers and corrections to what the story holds true.
use eidetic_core::contracts::{
    AnswerStoryQuestionCommand, ChangeStoryFactCommand, CommandEnvelope, KeepWrittenSceneCommand,
    RetireStoryFactCommand,
};
use eidetic_server::script_scene_keep;
use eidetic_server::state::AppState;
use eidetic_server::story_memory::service;
use tauri::Manager;

use crate::error::CommandError;

#[tauri::command]
pub async fn command_story_question_answer(
    app: tauri::AppHandle,
    command: CommandEnvelope<AnswerStoryQuestionCommand>,
) -> Result<(), CommandError> {
    let state = app.state::<AppState>().inner().clone();
    service::answer_question(&state, command)
        .await
        .map_err(CommandError::from)
}

#[tauri::command]
pub async fn command_story_fact_change(
    app: tauri::AppHandle,
    command: CommandEnvelope<ChangeStoryFactCommand>,
) -> Result<(), CommandError> {
    let state = app.state::<AppState>().inner().clone();
    service::change_fact(&state, command)
        .await
        .map_err(CommandError::from)
}

#[tauri::command]
pub async fn command_story_fact_retire(
    app: tauri::AppHandle,
    command: CommandEnvelope<RetireStoryFactCommand>,
) -> Result<(), CommandError> {
    let state = app.state::<AppState>().inner().clone();
    service::retire_fact(&state, command)
        .await
        .map_err(CommandError::from)
}

#[tauri::command]
pub async fn command_script_scene_keep(
    app: tauri::AppHandle,
    command: CommandEnvelope<KeepWrittenSceneCommand>,
) -> Result<(), CommandError> {
    let state = app.state::<AppState>().inner().clone();
    script_scene_keep::keep_written_scene(&state, command)
        .await
        .map_err(CommandError::from)
}
