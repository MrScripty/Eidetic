//! Asking the model what a scene will settle before its prose is written.
use std::path::Path;
use std::time::Duration;

use eidetic_core::contracts::StoryFactStamp;
use eidetic_core::timeline::node::NodeId;
use tokio::sync::watch;

use super::{End, Limits, Outcome, Task, Trace};
use crate::ai_backends::Backend;
use crate::state::AiConfig;
use crate::story_memory::plan::PlannedScene;
use crate::story_memory::tools::StoryTools;

const SYSTEM: &str = "You help write a screenplay. The writer has settled some of the story and you work out the rest.
Use the tools to check the story. Scenes have handles like S12 and facts have handles like F31; use them exactly as shown.
Facts marked writer are fixed. Facts under \"Settled later\" are not known yet: don't contradict them and don't reveal them.
The brief below is current, so ask only for what it leaves out. When you are done, call finish.";

/// A plan is a short list, so it gets a small share of what an open task may use.
const LIMITS: Limits = Limits {
    turns: 6,
    calls: 8,
    errors_in_a_row: 3,
    tokens: 40_000,
    time: Duration::from_secs(240),
};

pub(crate) struct ScenePlanning {
    pub outcome: Outcome,
    /// Absent when nothing usable came of it. The scene is then written from
    /// its brief alone.
    pub planned: Option<PlannedScene>,
    /// Facts the model was shown as true, as they stood.
    pub given: Vec<StoryFactStamp>,
}

/// Have the model list the facts a scene or beat will settle. Nothing is stored
/// but the trace; the plan is saved with the scene's text or not at all. `beat`
/// narrows the request to one beat.
pub(crate) async fn plan_scene(
    config: &AiConfig,
    path: &Path,
    node: NodeId,
    beat: Option<String>,
) -> Result<ScenePlanning, String> {
    let run_id = uuid::Uuid::new_v4().to_string();
    let (tools, brief, replaced) = {
        let (path, run_id) = (path.to_path_buf(), run_id.clone());
        tokio::task::spawn_blocking(move || {
            let mut tools = StoryTools::plan(&path, node, run_id)?;
            let (brief, replaced) = tools.planning_brief()?;
            Ok::<_, String>((tools, brief, replaced))
        })
        .await
        .map_err(|error| error.to_string())??
    };
    // Generation is stopped by dropping it, so nothing signals this.
    let (_keep, cancel) = watch::channel(false);
    let (outcome, tools) = super::run(
        &Backend::from_config(config),
        config,
        Task {
            system: SYSTEM.to_owned(),
            request: request(&brief, &replaced, beat.as_deref()),
            limits: LIMITS,
        },
        tools,
        cancel,
        Some(Trace::new(path, &run_id)),
    )
    .await;
    let complete = outcome.end == End::Finished;
    let usable = complete || matches!(outcome.end, End::OutOf(_));
    let (Some(tools), true) = (tools, usable) else {
        return Ok(ScenePlanning {
            outcome,
            planned: None,
            given: Vec::new(),
        });
    };
    let (planned, given) = tokio::task::spawn_blocking(move || tools.into_plan(complete))
        .await
        .map_err(|error| error.to_string())??;
    let nothing = planned.settles.is_empty() && planned.leave_out.is_empty();
    Ok(ScenePlanning {
        outcome,
        planned: (complete || !nothing).then_some(planned),
        given,
    })
}

fn request(brief: &str, replaced: &[String], beat: Option<&str>) -> String {
    let mut request = format!("{brief}\n\n");
    if !replaced.is_empty() {
        request.push_str(
            "The draft of this scene that is being replaced set these. Record again any that should stay true; the rest will be dropped:\n",
        );
        for line in replaced {
            request.push_str(&format!("{line}\n"));
        }
        request.push('\n');
    }
    if let Some(beat) = beat {
        request.push_str(&format!("{beat}\n\n"));
    }
    request.push_str(
        "This scene is about to be written. Before that, decide what it settles: lasting changes that later scenes must respect, such as where people end up, what they now hold, know or have lost, and who is hurt or dead. \
Follow the writer's notes and lines, and fill in only what they leave open. Don't repeat what is already true. \
Send all of it in one record_facts call, then call finish. If the scene settles nothing lasting, just call finish.",
    );
    request
}
