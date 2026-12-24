use eidetic_server::export::ExportFormat;
use eidetic_server::export_service::{self, ExportedFile};
use eidetic_server::script_import::{self, ImportScriptRequest, ImportedProject};
use eidetic_server::state::AppState;
use tauri::Manager;

use crate::error::CommandError;

#[tauri::command]
pub async fn script_export(
    app: tauri::AppHandle,
    format: ExportFormat,
) -> Result<ExportedFile, CommandError> {
    let state = app.state::<AppState>().inner().clone();
    export_service::export_script(&state, format)
        .await
        .map_err(CommandError::from)
}

#[tauri::command]
pub async fn script_import(
    app: tauri::AppHandle,
    request: ImportScriptRequest,
) -> Result<ImportedProject, CommandError> {
    let state = app.state::<AppState>().inner().clone();
    script_import::import_script(&state, request)
        .await
        .map_err(CommandError::from)
}
