//! An agent working on one scene of the open project.
use eidetic_core::timeline::node::NodeId;
use tokio::sync::watch;

use super::{Limits, Outcome, Task, Trace};
use crate::ai_backends::Backend;
use crate::backend_error::BackendError;
use crate::command_service_support::active_project_path;
use crate::state::{AppState, ServerEvent};
use crate::story_memory::service::scene_brief;
use crate::story_memory::tools::{StoryTool, StoryTools};

const SYSTEM: &str = "You help write a screenplay. The writer has settled some of the story and you work out the rest.
Use the tools to check the story. Scenes have handles like S12 and facts have handles like F31; use them exactly as shown.
Facts marked writer are fixed. Facts under \"Settled later\" are not known yet: don't contradict them and don't reveal them.
The brief below is current, so ask only for what it leaves out. When you are done, call finish.";

pub struct SceneTask {
    /// A scene, or a beat in one.
    pub node: NodeId,
    /// What to do, in words.
    pub request: String,
    pub tools: &'static [StoryTool],
    pub limits: Limits,
}

#[derive(Debug)]
pub struct SceneOutcome {
    pub run_id: String,
    pub outcome: Outcome,
    /// Facts the model was shown as true, for the receipt of the scene.
    pub given: Vec<u32>,
}

/// Give the model the scene's brief and its tools. Running out of budget is an
/// outcome and not an error, so the caller can still write from the brief.
pub async fn run_scene_task(
    state: &AppState,
    task: SceneTask,
    cancel: watch::Receiver<bool>,
) -> Result<SceneOutcome, BackendError> {
    let path = active_project_path(state)?;
    let config = state.ai_config.lock().clone();
    let run_id = uuid::Uuid::new_v4().to_string();
    let tools = {
        let (path, run_id) = (path.clone(), run_id.clone());
        tokio::task::spawn_blocking(move || StoryTools::open(&path, task.tools, run_id))
            .await
            .map_err(|error| BackendError::internal(error.to_string()))?
            .map_err(BackendError::internal)?
    };
    // Read after the tools open, so a change the brief missed counts as unseen.
    let brief = scene_brief(state, task.node).await?;
    let (outcome, tools) = super::run(
        &Backend::from_config(&config),
        &config,
        Task {
            system: SYSTEM.to_owned(),
            request: format!("{}\n\n{}", brief.text, task.request),
            limits: task.limits,
        },
        tools,
        cancel,
        Some(Trace::new(&path, &run_id)),
    )
    .await;
    if outcome.changed {
        let _ = state.events_tx.send(ServerEvent::BibleChanged);
    }
    let mut given = brief.given;
    given.extend(tools.map(|tools| tools.given()).unwrap_or_default());
    given.sort_unstable();
    given.dedup();
    Ok(SceneOutcome {
        run_id,
        outcome,
        given,
    })
}
