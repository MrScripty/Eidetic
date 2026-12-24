//! Writing every scene that is still missing, one after another in story order,
//! so that each is written from what the ones before it settled.
//!
//! A scene with AI text is written. A scene that holds only the writer's lines
//! may be finished in their eyes, so it is written in only when they ask.
use std::collections::HashMap;
use std::path::PathBuf;

use eidetic_core::Project;
use eidetic_core::contracts::{ScriptBlockProjection, ScriptSpanProvenance, StorySceneRef};
use eidetic_core::timeline::node::{NodeId, StoryLevel, StoryNode};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::ai_generation_service::{SEVERAL, stop_writing, write_node};
use crate::ai_service::active_sqlite_project;
use crate::backend_error::BackendError;
use crate::generation_problem::{GenerationProblem, GenerationProblemKind};
use crate::state::{AppState, ServerEvent};

/// The part of the story to look at: a node and everything in it, or all of it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FillScope {
    #[serde(default)]
    pub within: Option<Uuid>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FillRequest {
    #[serde(default)]
    pub within: Option<Uuid>,
    /// Also write around the writer's lines in scenes that hold nothing else.
    #[serde(default)]
    pub around_my_lines: bool,
}

/// What a run would find, in story order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct FillPreview {
    /// The part's own name; absent for the whole story.
    pub part: Option<String>,
    /// Have a note and no text.
    pub ready: Vec<StorySceneRef>,
    /// Hold only lines of the writer's own.
    pub with_my_lines: Vec<StorySceneRef>,
    pub nothing_to_go_on: Vec<StorySceneRef>,
    pub locked: Vec<StorySceneRef>,
    /// How many already have AI text.
    pub written: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FillRunState {
    Running,
    Finished,
    /// By the writer.
    Stopped,
    /// The model could not go on; the rest would have failed the same way.
    Halted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FillItemState {
    Waiting,
    Writing,
    Written,
    /// Not tried; `problem` says why.
    Skipped,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FillItem {
    pub scene: StorySceneRef,
    pub state: FillItemState,
    pub problem: Option<GenerationProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FillRun {
    pub id: Uuid,
    pub part: Option<String>,
    pub within: Option<Uuid>,
    pub around_my_lines: bool,
    pub state: FillRunState,
    pub items: Vec<FillItem>,
}

/// A scene without beats, or a beat: whatever holds its own text.
struct Unit {
    scene: StorySceneRef,
    holds: Holds,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Holds {
    AiText,
    WritersLines,
    OnlyANote,
    Nothing,
    Locked,
}

pub async fn preview_fill(state: &AppState, scope: FillScope) -> Result<FillPreview, BackendError> {
    let (part, units) = units(state, scope.within).await?;
    let mut preview = FillPreview {
        part,
        ..FillPreview::default()
    };
    for unit in units {
        match unit.holds {
            Holds::AiText => preview.written += 1,
            Holds::WritersLines => preview.with_my_lines.push(unit.scene),
            Holds::OnlyANote => preview.ready.push(unit.scene),
            Holds::Nothing => preview.nothing_to_go_on.push(unit.scene),
            Holds::Locked => preview.locked.push(unit.scene),
        }
    }
    Ok(preview)
}

/// Start writing. Scenes that cannot be written are listed as skipped at once,
/// so the writer sees the whole answer from the start.
pub async fn start_fill(state: &AppState, request: FillRequest) -> Result<FillRun, BackendError> {
    let retrieval_scope = state.vector_store.lock().scope();
    let session_id = *state.project_session_id.lock();
    let (part, units) = units(state, request.within).await?;
    let mut items = Vec::new();
    for unit in units {
        let (state, problem) = match unit.holds {
            Holds::AiText => continue,
            Holds::WritersLines if !request.around_my_lines => continue,
            Holds::WritersLines | Holds::OnlyANote => (FillItemState::Waiting, None),
            Holds::Nothing => (FillItemState::Skipped, Some(nothing_to_go_on())),
            Holds::Locked => (FillItemState::Skipped, Some(locked())),
        };
        items.push(FillItem {
            scene: unit.scene,
            state,
            problem,
        });
    }
    if !items
        .iter()
        .any(|item| item.state == FillItemState::Waiting)
    {
        return Err(GenerationProblem::new(
            GenerationProblemKind::NothingToGoOn,
            "No unwritten scene here has a note to write from.",
        )
        .into());
    }
    let run = FillRun {
        id: Uuid::new_v4(),
        part,
        within: request.within,
        around_my_lines: request.around_my_lines,
        state: FillRunState::Running,
        items,
    };
    {
        // One lock over the check and the claim, so two starts cannot both win.
        let mut fill = state.fill.lock();
        let running = fill
            .as_ref()
            .is_some_and(|run| run.state == FillRunState::Running);
        if running || !state.generating.lock().is_empty() {
            return Err(GenerationProblem::new(
                GenerationProblemKind::Busy,
                "The AI is already writing.",
            )
            .into());
        }
        if *state.project_session_id.lock() != session_id {
            return Err(BackendError::conflict("the open project changed"));
        }
        *fill = Some(run.clone());
    }
    announce(state, &run);
    let worker = state.clone();
    let id = run.id;
    state.task_supervisor.spawn(SEVERAL, async move {
        write_all(worker, id, retrieval_scope, session_id).await;
    });
    Ok(run)
}

/// The current run, or the last one of this project.
pub fn fill_status(state: &AppState) -> Option<FillRun> {
    state.fill.lock().clone()
}

/// Stop now. Finished scenes are kept, and the one being written goes back to
/// how it was.
pub async fn stop_fill(state: &AppState) -> Option<FillRun> {
    // While this is held no scene is halfway through being saved.
    let _session = state.project_session_gate.clone().lock_owned().await;
    if is_running(state) {
        stop_writing(
            state,
            "You stopped the AI. Nothing in this scene was changed.",
        )
        .await;
    }
    fill_status(state)
}

pub(crate) fn is_running(state: &AppState) -> bool {
    state
        .fill
        .lock()
        .as_ref()
        .is_some_and(|run| run.state == FillRunState::Running)
}

/// The run's task is gone. Whatever it had not finished waits again.
pub(crate) fn run_was_stopped(state: &AppState) {
    let Some(id) = fill_status(state).map(|run| run.id) else {
        return;
    };
    change(state, id, |run| {
        if run.state != FillRunState::Running {
            return false;
        }
        run.state = FillRunState::Stopped;
        for item in &mut run.items {
            if item.state == FillItemState::Writing {
                item.state = FillItemState::Waiting;
            }
        }
        true
    });
}

async fn write_all(state: AppState, id: Uuid, retrieval_scope: Uuid, session_id: Uuid) {
    let count = fill_status(&state).map_or(0, |run| run.items.len());
    for index in 0..count {
        let Some(run) = fill_status(&state).filter(|run| run.id == id) else {
            return;
        };
        let item = &run.items[index];
        if item.state != FillItemState::Waiting {
            continue;
        }
        let node_id = item.scene.node_id;
        let (item_state, problem) = match cannot_start(&state, &run, node_id).await {
            Some(problem) => (FillItemState::Skipped, Some(problem)),
            None => {
                set_item(&state, id, index, FillItemState::Writing, None);
                match write_node(&state, node_id, retrieval_scope, session_id).await {
                    Ok(()) => (FillItemState::Written, None),
                    Err(problem) => (FillItemState::Failed, Some(problem)),
                }
            }
        };
        let halted = problem.as_ref().is_some_and(|problem| {
            matches!(
                problem.kind,
                GenerationProblemKind::ModelUnavailable | GenerationProblemKind::Stopped
            )
        });
        set_item(&state, id, index, item_state, problem);
        if halted {
            finish(&state, id, FillRunState::Halted);
            return;
        }
    }
    finish(&state, id, FillRunState::Finished);
}

/// The writer may write in, lock or delete a scene while the ones before it are
/// written.
async fn cannot_start(state: &AppState, run: &FillRun, node: NodeId) -> Option<GenerationProblem> {
    let changed =
        |message: &str| GenerationProblem::new(GenerationProblemKind::StoryChanged, message);
    let units = match units(state, Some(node.0)).await {
        Ok((_, units)) => units,
        Err(BackendError::NotFound(_)) => return Some(changed("This scene was deleted.")),
        Err(error) => return Some(error.into()),
    };
    match units.iter().find(|unit| unit.scene.node_id == node) {
        None => Some(changed("This scene now has beats of its own.")),
        Some(unit) => match unit.holds {
            Holds::AiText => Some(changed("This scene has been written since.")),
            Holds::WritersLines if !run.around_my_lines => {
                Some(changed("You have started this scene yourself."))
            }
            Holds::Locked => Some(locked()),
            Holds::Nothing => Some(nothing_to_go_on()),
            Holds::WritersLines | Holds::OnlyANote => None,
        },
    }
}

fn nothing_to_go_on() -> GenerationProblem {
    GenerationProblem::new(
        GenerationProblemKind::NothingToGoOn,
        "It has no note and no line of yours.",
    )
}

fn locked() -> GenerationProblem {
    GenerationProblem::new(GenerationProblemKind::Locked, "It is locked.")
}

fn set_item(
    state: &AppState,
    id: Uuid,
    index: usize,
    item_state: FillItemState,
    problem: Option<GenerationProblem>,
) {
    change(state, id, |run| {
        run.items[index].state = item_state;
        run.items[index].problem = problem;
        true
    });
}

fn finish(state: &AppState, id: Uuid, ended: FillRunState) {
    change(state, id, |run| {
        run.state = ended;
        true
    });
}

/// Change one run and announce it. A run that is no longer the project's own
/// changes nothing.
fn change(state: &AppState, id: Uuid, change: impl FnOnce(&mut FillRun) -> bool) {
    let mut fill = state.fill.lock();
    if let Some(run) = fill.as_mut().filter(|run| run.id == id)
        && change(run)
    {
        announce(state, run);
    }
}

fn announce(state: &AppState, run: &FillRun) {
    let _ = state
        .events_tx
        .send(ServerEvent::FillChanged { run: run.clone() });
}

/// Everything in a part that holds its own text, in story order, and the
/// part's name.
async fn units(
    state: &AppState,
    within: Option<Uuid>,
) -> Result<(Option<String>, Vec<Unit>), BackendError> {
    let (project, path) = active_sqlite_project(state).await?;
    let part = within
        .map(|id| {
            project
                .timeline
                .node(NodeId(id))
                .map(|node| node.name.clone())
                .map_err(|_| BackendError::not_found("That part of the story no longer exists."))
        })
        .transpose()?;
    let units = tokio::task::spawn_blocking(move || read_units(path, &project, within))
        .await
        .map_err(|error| BackendError::internal(error.to_string()))?
        .map_err(|error| BackendError::internal(error.to_string()))?;
    Ok((part, units))
}

fn read_units(
    path: PathBuf,
    project: &Project,
    within: Option<Uuid>,
) -> Result<Vec<Unit>, crate::history_store::HistoryStoreError> {
    let conn = crate::sqlite::open_write_connection(&path)?;
    crate::script_store::create_schema(&conn)?;
    crate::story_memory::create_schema(&conn)?;
    let order = crate::story_memory::StoryOrder::load(&conn)?;
    let parents: HashMap<NodeId, Option<NodeId>> = project
        .timeline
        .nodes
        .iter()
        .map(|node| (node.id, node.parent_id))
        .collect();
    let inside = |node: &StoryNode| {
        let Some(within) = within.map(NodeId) else {
            return true;
        };
        let mut at = Some(node.id);
        // A chain of parents is never longer than the list of nodes.
        for _ in 0..=parents.len() {
            match at {
                Some(id) if id == within => return true,
                Some(id) => at = parents.get(&id).copied().flatten(),
                None => return false,
            }
        }
        false
    };
    let mut nodes: Vec<&StoryNode> = project
        .timeline
        .nodes
        .iter()
        .filter(|node| match node.level {
            StoryLevel::Beat => true,
            StoryLevel::Scene => !project
                .timeline
                .children_of(node.id)
                .iter()
                .any(|child| child.level == StoryLevel::Beat),
            _ => false,
        })
        .filter(|node| inside(node))
        .collect();
    nodes.sort_by_key(|node| {
        let scene = match node.level {
            StoryLevel::Beat => node.parent_id.unwrap_or(node.id),
            _ => node.id,
        };
        let rank = order
            .by_node(&scene.0.to_string())
            .and_then(|scene| order.rank(scene.number));
        (
            rank.unwrap_or(usize::MAX),
            node.time_range.start_ms,
            node.sort_order,
        )
    });
    nodes
        .into_iter()
        .map(|node| {
            let segment = crate::script_scene_layout::segment_id(node.id);
            let blocks = crate::script_store::load_blocks(&conn, &segment)?;
            Ok(Unit {
                scene: StorySceneRef {
                    node_id: node.id,
                    title: node.name.clone(),
                },
                holds: holds(node, &blocks),
            })
        })
        .collect()
}

fn holds(node: &StoryNode, blocks: &[ScriptBlockProjection]) -> Holds {
    let mut written = blocks
        .iter()
        .filter(|block| !block.block.text.trim().is_empty())
        .peekable();
    let has_text = written.peek().is_some();
    let has_ai_text = written.any(|block| {
        block
            .spans
            .iter()
            .any(|span| span.provenance == ScriptSpanProvenance::AiGenerated)
    });
    if has_ai_text {
        Holds::AiText
    } else if node.locked {
        Holds::Locked
    } else if has_text {
        Holds::WritersLines
    } else if node.content.notes.trim().is_empty() {
        Holds::Nothing
    } else {
        Holds::OnlyANote
    }
}
