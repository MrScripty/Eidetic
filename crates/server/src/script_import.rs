//! Opens a script from another application as a new project. The imported text
//! is recorded as the writer's own, so AI drafting leaves it alone.
use eidetic_core::contracts::{
    ChangeEvent, ChangeEventKind, CommandEnvelope, ScriptBlock, ScriptBlockId, ScriptBlockKind,
    ScriptDocument, ScriptDocumentId, ScriptSegment, ScriptSegmentId, ScriptSegmentStatus,
    ScriptSpanProvenance,
};
use eidetic_core::script::{Element, Imported, fdx, fountain, layout};
use eidetic_core::timeline::node::{NodeId, StoryLevel};
use eidetic_core::timeline::timing::TimeRange;
use eidetic_core::{PAGE_MS, structured_project};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::backend_error::BackendError;
use crate::command_service::map_script_document_error;
use crate::script_document_command::{self, ScriptDocumentCommandError};
use crate::state::AppState;
use crate::{history_store, project_service, script_store};

/// Far beyond any screenplay, and small enough to refuse a wrong file quickly.
const MAX_BYTES: usize = 20 * 1024 * 1024;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportScriptRequest {
    pub file_name: String,
    pub text: String,
}

#[derive(Debug, Serialize)]
pub struct ImportedProject {
    pub project: serde_json::Value,
    /// What the file contained that was changed or left out.
    pub notices: Vec<String>,
}

pub async fn import_script(
    state: &AppState,
    request: ImportScriptRequest,
) -> Result<ImportedProject, BackendError> {
    let script = read(&request)?;
    let name = project_name(&script, &request.file_name);
    let scenes = scenes(&script.elements);
    let acts = vec![(
        "Script",
        scenes
            .iter()
            .map(|scene| (scene.name.clone(), scene.range))
            .collect(),
    )];
    let project = structured_project(name.clone(), "Imported Script", acts);
    let nodes = project
        .timeline
        .nodes
        .iter()
        .filter(|node| node.level == StoryLevel::Scene)
        .map(|node| node.id)
        .collect::<Vec<_>>();
    let scenes: Vec<_> = nodes.into_iter().zip(scenes).collect();
    let project = project_service::open_new_project(state, project, move |conn| {
        store(conn, &name, &scenes).map_err(map_script_document_error)
    })
    .await?;
    Ok(ImportedProject {
        project,
        notices: script.notices,
    })
}

fn read(request: &ImportScriptRequest) -> Result<Imported, BackendError> {
    if request.text.len() > MAX_BYTES {
        return Err(BackendError::bad_request(
            "This file is too large to be a screenplay.",
        ));
    }
    let extension = request
        .file_name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_lowercase())
        .unwrap_or_default();
    let script = match extension.as_str() {
        "fdx" => fdx::read(&request.text).map_err(BackendError::bad_request)?,
        "fountain" | "spmd" | "txt" => fountain::read(&request.text),
        _ => {
            return Err(BackendError::bad_request(
                "Choose a Fountain (.fountain, .txt) or Final Draft (.fdx) file.",
            ));
        }
    };
    if script.elements.is_empty() {
        return Err(BackendError::bad_request(
            "No screenplay was found in this file.",
        ));
    }
    Ok(script)
}

fn project_name(script: &Imported, file_name: &str) -> String {
    let file = file_name
        .rsplit_once('.')
        .map_or(file_name, |(name, _)| name);
    let name: String = script
        .title
        .as_deref()
        .unwrap_or(file)
        .chars()
        .map(|value| {
            if crate::validation::is_name_character(value) {
                value
            } else {
                ' '
            }
        })
        .take(100)
        .collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        "Imported script".into()
    } else {
        name
    }
}

struct Scene {
    name: String,
    range: TimeRange,
    elements: Vec<Element>,
}

/// One clip for each scene heading, as long as its pages.
fn scenes(elements: &[Element]) -> Vec<Scene> {
    let lengths = layout::layout(elements).scenes;
    let mut scenes: Vec<Scene> = Vec::new();
    let mut start_ms = 0;
    for (index, element) in elements.iter().enumerate() {
        if scenes.is_empty() || element.kind == ScriptBlockKind::SceneHeading {
            let eighths = lengths
                .iter()
                .find(|scene| scene.element == index)
                .map_or(1, |scene| scene.eighths as u64);
            let end_ms = start_ms + eighths * PAGE_MS / 8;
            let name = if element.kind == ScriptBlockKind::SceneHeading {
                element
                    .text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            } else {
                "Opening".into()
            };
            scenes.push(Scene {
                name: name.chars().take(120).collect(),
                range: TimeRange { start_ms, end_ms },
                elements: Vec::new(),
            });
            start_ms = end_ms;
        }
        if let Some(scene) = scenes.last_mut() {
            scene.elements.push(element.clone());
        }
    }
    scenes
}

fn store(
    conn: &mut Connection,
    title: &str,
    scenes: &[(NodeId, Scene)],
) -> Result<(), ScriptDocumentCommandError> {
    let invalid = |error: &dyn std::fmt::Display| {
        ScriptDocumentCommandError::InvalidCommand(error.to_string())
    };
    script_store::create_schema(conn)?;
    let document = ScriptDocument {
        id: ScriptDocumentId::new("script.document.main").map_err(|error| invalid(&error))?,
        title: title.into(),
        sort_order: 0,
    };
    let command = CommandEnvelope::new(serde_json::json!({ "title": title }));
    let event = ChangeEvent::new(command.id, ChangeEventKind::UserEdit, "import a screenplay");
    let mut revisions = vec![script_document_command::document_revision(
        &document, false, event.id,
    )];
    let mut rows = Vec::new();
    for (node, scene) in scenes {
        let segment = ScriptSegment {
            id: ScriptSegmentId::new(format!("script.segment.{}", node.0))
                .map_err(|error| invalid(&error))?,
            document_id: document.id.clone(),
            source_node_id: Some(node.0.to_string()),
            start_ms: scene.range.start_ms,
            end_ms: scene.range.end_ms,
            status: ScriptSegmentStatus::Current,
            sort_order: 0,
        };
        revisions.push(script_document_command::segment_revision(
            &segment, None, event.id,
        ));
        let mut blocks = Vec::new();
        for (index, element) in scene.elements.iter().enumerate() {
            let order = index as u32 + 1;
            let block = ScriptBlock {
                id: ScriptBlockId::new(format!("script.block.{}.import.{order}", node.0))
                    .map_err(|error| invalid(&error))?,
                segment_id: segment.id.clone(),
                block_kind: element.kind.clone(),
                text: element.text.clone(),
                sort_order: order,
            };
            let span = script_document_command::generated_span_for_block(
                &block,
                ScriptSpanProvenance::Imported,
            )?;
            revisions.push(script_document_command::block_revision(
                &block, None, event.id,
            ));
            blocks.push((block, span));
        }
        rows.push((segment, blocks));
    }
    history_store::record_change_with(conn, &command, "script.import", &event, &revisions, |tx| {
        script_store::upsert_document_in_transaction(tx, &document, event.id)?;
        for (segment, blocks) in &rows {
            script_store::upsert_segment_in_transaction(tx, segment, event.id)?;
            for (block, span) in blocks {
                script_store::upsert_block_in_transaction(tx, block, event.id)?;
                script_store::upsert_span_in_transaction(tx, span, event.id)?;
            }
        }
        Ok(())
    })?;
    Ok(())
}

#[cfg(test)]
#[path = "script_import_tests.rs"]
mod tests;
