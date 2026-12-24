//! Commands for the page editor.
use eidetic_core::contracts::{
    CommandEnvelope, ReviseSceneCommand, ScriptBlockKind, StartSceneCommand,
};
use eidetic_core::script::Element;
use eidetic_core::script::layout::{Layout, layout};
use eidetic_server::command_service::ScriptDocumentCommandResponse;
use eidetic_server::export::read_block;
use eidetic_server::script_scene_service;
use eidetic_server::state::AppState;
use serde::Deserialize;
use tauri::Manager;

use crate::error::CommandError;

#[tauri::command]
pub async fn command_script_scene_revise(
    app: tauri::AppHandle,
    command: CommandEnvelope<ReviseSceneCommand>,
) -> Result<ScriptDocumentCommandResponse, CommandError> {
    let state = app.state::<AppState>().inner().clone();
    script_scene_service::revise_scene(&state, command)
        .await
        .map_err(CommandError::from)
}

#[tauri::command]
pub async fn command_script_scene_start(
    app: tauri::AppHandle,
    command: CommandEnvelope<StartSceneCommand>,
) -> Result<ScriptDocumentCommandResponse, CommandError> {
    let state = app.state::<AppState>().inner().clone();
    script_scene_service::start_scene(&state, command)
        .await
        .map_err(CommandError::from)
}

/// Page breaks and page count for text on screen. Nothing is stored.
#[tauri::command(async)]
pub fn script_layout(elements: Vec<Element>) -> Layout {
    layout(&elements)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockText {
    pub kind: ScriptBlockKind,
    pub text: String,
    pub generated: bool,
}

/// Screenplay elements inside each saved block or pasted passage.
#[tauri::command(async)]
pub fn script_read_blocks(blocks: Vec<BlockText>) -> Vec<Vec<Element>> {
    blocks
        .iter()
        .map(|block| read_block(&block.kind, &block.text, block.generated))
        .collect()
}
