//! Story memory for the app: the same reads and writes the agent tools use.
use eidetic_core::contracts::*;
use eidetic_core::timeline::node::NodeId;
use rusqlite::Connection;
use serde::Serialize;

use super::affected::Affected;
use super::facts::{self, Fact};
use super::order::Scene;
use super::read::{Memory, ReadError};
use super::record::{self, FactOutcome};
use super::render::estimated_tokens;
use super::scenes;
use super::tools::now_ms;
use crate::backend_error::BackendError;
use crate::command_service_support::{active_project_path, map_history_error};
use crate::history_store::{HistoryStoreError, RecordChangeOutcome};
use crate::state::{AppState, ServerEvent};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SceneBrief {
    pub text: String,
    /// Facts shown as true. Save them as the scene's receipt with its text.
    pub given: Vec<u32>,
    /// Characters divided by four, not a tokenizer count.
    pub estimated_tokens: usize,
}

/// What needs the writer's eye.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoryAttention {
    /// Each question with the writer's fact it disagrees with.
    pub questions: Vec<(Fact, Option<Fact>)>,
    /// Facts whose starting scene was deleted, so they are true nowhere.
    pub without_a_start: Vec<Fact>,
    /// Scenes placed against a scene that was deleted.
    pub displaced: Vec<Scene>,
}

/// The brief for a scene, or for the scene a beat belongs to.
pub async fn scene_brief(state: &AppState, node: NodeId) -> Result<SceneBrief, BackendError> {
    read(state, move |memory| {
        let Some(scene) = memory.scene_of_node(&node.0.to_string())? else {
            return Err(ReadError::Caller(
                "Only a scene or a beat in one has a brief.".into(),
            ));
        };
        let answer = memory.scene_brief(&scene.handle())?;
        Ok(SceneBrief {
            estimated_tokens: estimated_tokens(&answer.text),
            text: answer.text,
            given: answer.given,
        })
    })
    .await
}

/// Scenes in story order.
pub async fn story_order(state: &AppState) -> Result<Vec<Scene>, BackendError> {
    read(state, |memory| Ok(memory.order.scenes.clone())).await
}

/// Facts that start in a scene.
pub async fn scene_facts(state: &AppState, scene: NodeId) -> Result<Vec<Fact>, BackendError> {
    read(state, move |memory| {
        match memory.order.by_node(&scene.0.to_string()) {
            Some(scene) => Ok(facts::starting_in(memory.conn, scene.number)?),
            None => Err(ReadError::Caller("That scene no longer exists.".into())),
        }
    })
    .await
}

pub async fn attention(state: &AppState) -> Result<StoryAttention, BackendError> {
    read(state, |memory| {
        let questions = facts::questions(memory.conn)?
            .into_iter()
            .map(|fact| {
                let against = fact
                    .disputes
                    .map(|number| facts::by_number(memory.conn, number))
                    .transpose()?
                    .flatten();
                Ok((fact, against))
            })
            .collect::<Result<_, HistoryStoreError>>()?;
        Ok(StoryAttention {
            questions,
            without_a_start: facts::list(
                memory.conn,
                "f.status = 'current' AND f.number > ?1 AND f.from_scene IN (
                    SELECT number FROM story_scenes WHERE node_id NOT IN
                        (SELECT id FROM nodes WHERE level = 'Scene')) ORDER BY f.number",
                0,
            )?,
            displaced: memory
                .order
                .scenes
                .iter()
                .filter(|scene| scene.lost_anchor)
                .cloned()
                .collect(),
        })
    })
    .await
}

pub async fn scenes_affected(state: &AppState, fact: u32) -> Result<Vec<Affected>, BackendError> {
    read(state, move |memory| {
        let fact = memory.fact(&format!("F{fact}"))?;
        memory.affected(&fact)
    })
    .await
}

/// Open questions as the interface shows them.
pub async fn question_list(state: &AppState) -> Result<StoryQuestionListProjection, BackendError> {
    read(state, |memory| {
        Ok(StoryQuestionListProjection {
            questions: memory.open_questions()?,
        })
    })
    .await
}

/// What a scene decided, for the scene or a beat in it.
pub async fn scene_statements(
    state: &AppState,
    node: NodeId,
) -> Result<SceneStatementsProjection, BackendError> {
    read(state, move |memory| memory.scene_statements(node)).await
}

/// Written scenes that a change to a fact would touch.
pub async fn touched_scenes(
    state: &AppState,
    fact: u32,
) -> Result<Vec<StoryTouchedScene>, BackendError> {
    read(state, move |memory| {
        match facts::by_number(memory.conn, fact)? {
            Some(fact) => memory.touched_scenes(&fact),
            None => Err(ReadError::Caller("That is no longer in the story.".into())),
        }
    })
    .await
}

/// Put the writer's value in the place of a fact or a question.
pub async fn change_fact(
    state: &AppState,
    command: CommandEnvelope<ChangeStoryFactCommand>,
) -> Result<(), BackendError> {
    write(state, move |conn| {
        record::change_fact(conn, &command, now_ms())
    })
    .await?
    .map_err(BackendError::bad_request)
}

pub async fn record_facts(
    state: &AppState,
    command: CommandEnvelope<RecordStoryFactsCommand>,
) -> Result<Vec<FactOutcome>, BackendError> {
    write(state, move |conn| {
        record::record_facts(conn, &command, None, now_ms())
    })
    .await
}

pub async fn revise_fact(
    state: &AppState,
    command: CommandEnvelope<ReviseStoryFactCommand>,
) -> Result<FactOutcome, BackendError> {
    write(state, move |conn| {
        record::revise_fact(conn, &command, now_ms())
    })
    .await
}

pub async fn retire_fact(
    state: &AppState,
    command: CommandEnvelope<RetireStoryFactCommand>,
) -> Result<(), BackendError> {
    write(state, move |conn| {
        Ok((record::retire_fact(conn, &command, now_ms())?, ()))
    })
    .await
}

pub async fn answer_question(
    state: &AppState,
    command: CommandEnvelope<AnswerStoryQuestionCommand>,
) -> Result<(), BackendError> {
    write(state, move |conn| {
        Ok((record::answer_question(conn, &command, now_ms())?, ()))
    })
    .await
}

pub async fn set_placement(
    state: &AppState,
    command: CommandEnvelope<SetStoryPlacementCommand>,
) -> Result<(), BackendError> {
    write(state, move |conn| {
        Ok((scenes::set_placement(conn, &command, now_ms())?, ()))
    })
    .await
}

pub async fn record_receipt(
    state: &AppState,
    command: CommandEnvelope<RecordSceneReceiptCommand>,
) -> Result<(), BackendError> {
    write(state, move |conn| {
        Ok((scenes::record_receipt(conn, &command, now_ms())?, ()))
    })
    .await
}

async fn read<T: Send + 'static>(
    state: &AppState,
    work: impl FnOnce(&Memory<'_>) -> Result<T, ReadError> + Send + 'static,
) -> Result<T, BackendError> {
    let path = active_project_path(state)?;
    tokio::task::spawn_blocking(move || {
        let conn = crate::sqlite::open_write_connection(&path)
            .map_err(|error| BackendError::internal(error.to_string()))?;
        super::create_schema(&conn).map_err(map_history_error)?;
        let snapshot = conn
            .unchecked_transaction()
            .map_err(|error| BackendError::internal(error.to_string()))?;
        let memory = Memory::load(&snapshot).map_err(map_history_error)?;
        work(&memory).map_err(|error| match error {
            ReadError::Caller(message) => BackendError::bad_request(message),
            ReadError::Store(error) => map_history_error(error),
        })
    })
    .await
    .map_err(|error| BackendError::internal(format!("story memory read stopped: {error}")))?
}

async fn write<T: Send + 'static>(
    state: &AppState,
    work: impl FnOnce(&mut Connection) -> Result<(RecordChangeOutcome, T), HistoryStoreError>
    + Send
    + 'static,
) -> Result<T, BackendError> {
    let path = active_project_path(state)?;
    let (outcome, value) = tokio::task::spawn_blocking(move || {
        let mut conn = crate::sqlite::open_write_connection(&path)
            .map_err(|error| BackendError::internal(error.to_string()))?;
        work(&mut conn).map_err(map_history_error)
    })
    .await
    .map_err(|error| BackendError::internal(format!("story memory write stopped: {error}")))??;
    if outcome == RecordChangeOutcome::Recorded {
        let _ = state.events_tx.send(ServerEvent::BibleChanged);
    }
    Ok(value)
}
