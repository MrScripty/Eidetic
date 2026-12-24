//! Exports the active project's screenplay to a file the writer can find.
use std::io::Write;
use std::path::{Path, PathBuf};

use eidetic_core::contracts::ScriptDocumentId;
use serde::Serialize;

use crate::backend_error::BackendError;
use crate::command_service_support::map_history_error;
use crate::export::{ExportFormat, render};
use crate::script_store;
use crate::state::AppState;

const MAIN_SCRIPT_DOCUMENT_ID: &str = "script.document.main";

#[derive(Debug, Serialize)]
pub struct ExportedFile {
    pub path: PathBuf,
}

pub async fn export_script(
    state: &AppState,
    format: ExportFormat,
) -> Result<ExportedFile, BackendError> {
    export_to(state, format, export_dir()?).await
}

/// Downloads is where people look for a file an app just gave them.
fn export_dir() -> Result<PathBuf, BackendError> {
    dirs::download_dir()
        .or_else(dirs::document_dir)
        .or_else(dirs::home_dir)
        .ok_or_else(|| BackendError::internal("no folder is available for exported scripts"))
}

async fn export_to(
    state: &AppState,
    format: ExportFormat,
    directory: PathBuf,
) -> Result<ExportedFile, BackendError> {
    let (title, path) = {
        let guard = state.project.lock();
        let project = guard.as_ref().ok_or_else(BackendError::no_project)?;
        let path = state
            .project_database
            .active_path()
            .ok_or_else(BackendError::no_project)?;
        (project.name.clone(), path)
    };
    tokio::task::spawn_blocking(move || {
        let conn = crate::sqlite::open_write_connection(&path)
            .map_err(|error| BackendError::internal(error.to_string()))?;
        script_store::create_schema(&conn).map_err(map_history_error)?;
        let document_id = ScriptDocumentId::new(MAIN_SCRIPT_DOCUMENT_ID)
            .map_err(|error| BackendError::bad_request(error.to_string()))?;
        let projection = script_store::load_document_projection(&conn, &document_id)
            .map_err(map_history_error)?
            .ok_or_else(|| {
                BackendError::not_found("There is nothing to export yet. Write a scene first.")
            })?;
        let bytes = render(format, &title, &projection).map_err(BackendError::bad_request)?;
        write_new(&directory, &title, format.extension(), &bytes)
            .map(|path| ExportedFile { path })
            .map_err(|error| BackendError::internal(format!("cannot save the export: {error}")))
    })
    .await
    .map_err(|error| BackendError::internal(format!("export task failed: {error}")))?
}

/// Create a file that did not exist. An earlier draft is never overwritten.
fn write_new(
    directory: &Path,
    title: &str,
    extension: &str,
    bytes: &[u8],
) -> std::io::Result<PathBuf> {
    let name: String = title
        .chars()
        .map(|value| {
            if value.is_control() || r#"<>:"/\|?*"#.contains(value) {
                '-'
            } else {
                value
            }
        })
        .take(100)
        .collect();
    let name = match name.trim().trim_matches('.') {
        "" => "Untitled",
        name => name,
    };
    std::fs::create_dir_all(directory)?;
    for copy in 1u32.. {
        let path = directory.join(if copy == 1 {
            format!("{name}.{extension}")
        } else {
            format!("{name} {copy}.{extension}")
        });
        match std::fs::File::create_new(&path) {
            Ok(mut file) => {
                file.write_all(bytes)?;
                file.sync_all()?;
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::other("no unused file name"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use eidetic_core::Template;
    use uuid::Uuid;

    fn directory() -> PathBuf {
        std::env::temp_dir().join(format!("eidetic-export-{}", Uuid::new_v4()))
    }

    #[tokio::test]
    async fn export_requires_a_project_and_a_script() {
        let state = AppState::new().await;
        let error = export_to(&state, ExportFormat::Pdf, directory())
            .await
            .unwrap_err();
        assert_eq!(error.message(), "no project loaded");

        let path = directory().with_extension("db");
        *state.project.lock() = Some(Template::MultiCam.build_project("Export Test"));
        state.project_database.set_active_path(path.clone());
        let error = export_to(&state, ExportFormat::Pdf, directory())
            .await
            .unwrap_err();
        assert!(error.message().contains("nothing to export"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn an_earlier_export_is_never_overwritten() {
        let directory = directory();
        let first = write_new(&directory, "Low/Tide", "pdf", b"one").unwrap();
        let second = write_new(&directory, "Low/Tide", "pdf", b"two").unwrap();
        assert_eq!(first, directory.join("Low-Tide.pdf"));
        assert_eq!(second, directory.join("Low-Tide 2.pdf"));
        assert_eq!(std::fs::read(first).unwrap(), b"one");
        let _ = std::fs::remove_dir_all(directory);
    }
}
