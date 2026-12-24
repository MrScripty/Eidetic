//! What a run sent, what came back, and what it cost, kept with the project.
use std::path::{Path, PathBuf};

use eidetic_core::contracts::{
    ChangeEvent, ChangeEventKind, CommandEnvelope, CommandId, FieldDelta, FieldValue, ObjectKind,
    ObjectRevision, RevisionOperation,
};
use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::Value;

use crate::history_store::{self, HistoryStoreError};
use crate::story_memory::tools::now_ms;

/// Older runs keep their summary and lose their turns.
const RUNS_WITH_TURNS: u32 = 50;

const SCHEMA_SQL: &str = "
CREATE TABLE IF NOT EXISTS agent_loop_runs (
    id                TEXT PRIMARY KEY,
    task              TEXT NOT NULL,
    started_at_ms     INTEGER NOT NULL,
    ended_at_ms       INTEGER,
    model             TEXT,
    outcome           TEXT,
    summary           TEXT,
    turns             INTEGER,
    calls             INTEGER,
    prompt_tokens     INTEGER,
    completion_tokens INTEGER,
    tokens_estimated  INTEGER
);
CREATE INDEX IF NOT EXISTS idx_agent_loop_runs_started ON agent_loop_runs(started_at_ms);
CREATE TABLE IF NOT EXISTS agent_loop_turns (
    run_id            TEXT NOT NULL REFERENCES agent_loop_runs(id),
    turn              INTEGER NOT NULL,
    call_style        TEXT NOT NULL,
    first_message     INTEGER NOT NULL,
    messages_json     TEXT NOT NULL,
    tools_json        TEXT,
    raw_reply         TEXT NOT NULL,
    results_json      TEXT NOT NULL,
    model             TEXT NOT NULL,
    prompt_tokens     INTEGER,
    completion_tokens INTEGER,
    elapsed_ms        INTEGER NOT NULL,
    PRIMARY KEY (run_id, turn)
) WITHOUT ROWID;
";

/// One request and its reply. `messages` are those added since the last turn,
/// starting at position `first_message`; zero means the whole conversation.
#[derive(Debug, Clone, Default)]
pub(super) struct TurnRecord {
    pub turn: u32,
    pub call_style: &'static str,
    pub first_message: usize,
    pub messages: Vec<Value>,
    pub tools: Option<Vec<Value>>,
    pub raw_reply: String,
    /// Each call with the text it returned.
    pub results: Vec<Value>,
    pub model: String,
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub(super) struct RunEnd {
    pub outcome: String,
    pub summary: Option<String>,
    pub model: String,
    pub turns: u32,
    pub calls: u32,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub tokens_estimated: bool,
}

/// Writes happen on a blocking thread. A trace that cannot be written never
/// stops the run; the first failure is reported with the outcome.
#[derive(Clone)]
pub struct Trace {
    path: PathBuf,
    run_id: String,
}

impl Trace {
    pub fn new(path: &Path, run_id: &str) -> Self {
        Self {
            path: path.to_owned(),
            run_id: run_id.to_owned(),
        }
    }

    pub(super) async fn start(&self, task: String) -> Result<(), String> {
        let run_id = self.run_id.clone();
        self.write(move |conn| {
            conn.execute_batch(SCHEMA_SQL)?;
            #[derive(Serialize)]
            struct Start<'a> {
                run_id: &'a str,
                task: &'a str,
            }
            let payload = Start {
                run_id: &run_id,
                task: &task,
            };
            let fields = [FieldDelta::new(
                "task",
                None,
                Some(FieldValue::Text(task.clone())),
            )];
            let operation = RevisionOperation::Create;
            change(
                conn,
                "agent_loop.start",
                &payload,
                &run_id,
                operation,
                &fields,
                |tx| {
                    tx.execute(
                        "INSERT INTO agent_loop_runs (id, task, started_at_ms) VALUES (?1, ?2, ?3)",
                        params![run_id, task, now_ms() as i64],
                    )?;
                    tx.execute(
                        "DELETE FROM agent_loop_turns WHERE run_id NOT IN (
                        SELECT id FROM agent_loop_runs ORDER BY started_at_ms DESC, id LIMIT ?1)",
                        [RUNS_WITH_TURNS],
                    )?;
                    Ok(())
                },
            )
        })
        .await
    }

    pub(super) async fn turn(&self, record: TurnRecord) -> Result<(), String> {
        let run_id = self.run_id.clone();
        self.write(move |conn| {
            conn.execute(
                "INSERT INTO agent_loop_turns VALUES
                 (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    run_id,
                    record.turn,
                    record.call_style,
                    record.first_message as i64,
                    serde_json::to_string(&record.messages)?,
                    record
                        .tools
                        .map(|t| serde_json::to_string(&t))
                        .transpose()?,
                    record.raw_reply,
                    serde_json::to_string(&record.results)?,
                    record.model,
                    record.prompt_tokens.map(|tokens| tokens as i64),
                    record.completion_tokens.map(|tokens| tokens as i64),
                    record.elapsed_ms as i64,
                ],
            )?;
            Ok(())
        })
        .await
    }

    pub(super) async fn finish(&self, end: RunEnd) -> Result<(), String> {
        let run_id = self.run_id.clone();
        self.write(move |conn| {
            let text = |value: &str| Some(FieldValue::Text(value.to_owned()));
            let fields = [
                FieldDelta::new("outcome", None, text(&end.outcome)),
                FieldDelta::new("summary", None, end.summary.as_deref().and_then(text)),
            ];
            let operation = RevisionOperation::Update;
            change(
                conn,
                "agent_loop.finish",
                &end,
                &run_id,
                operation,
                &fields,
                |tx| {
                    tx.execute(
                        "UPDATE agent_loop_runs SET ended_at_ms = ?2, model = ?3, outcome = ?4,
                        summary = ?5, turns = ?6, calls = ?7, prompt_tokens = ?8,
                        completion_tokens = ?9, tokens_estimated = ?10 WHERE id = ?1",
                        params![
                            run_id,
                            now_ms() as i64,
                            end.model,
                            end.outcome,
                            end.summary,
                            end.turns,
                            end.calls,
                            end.prompt_tokens as i64,
                            end.completion_tokens as i64,
                            end.tokens_estimated,
                        ],
                    )?;
                    Ok(())
                },
            )
        })
        .await
    }

    async fn write(
        &self,
        work: impl FnOnce(&mut Connection) -> Result<(), HistoryStoreError> + Send + 'static,
    ) -> Result<(), String> {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || {
            let mut conn = crate::sqlite::open_write_connection(&path)?;
            history_store::create_schema(&conn)?;
            work(&mut conn)
        })
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error: HistoryStoreError| error.to_string())
    }
}

fn change<T: Serialize>(
    conn: &mut Connection,
    kind: &str,
    payload: &T,
    run_id: &str,
    operation: RevisionOperation,
    fields: &[FieldDelta],
    work: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<(), HistoryStoreError>,
) -> Result<(), HistoryStoreError> {
    let command = CommandEnvelope {
        id: CommandId::new(),
        payload,
    };
    let event = ChangeEvent::new(command.id, ChangeEventKind::AgentWorkflow, kind)
        .with_created_at_ms(now_ms());
    let revision = fields.iter().cloned().fold(
        ObjectRevision::new(ObjectKind::AgentRun, run_id, event.id, operation),
        ObjectRevision::with_field,
    );
    history_store::record_change_with(conn, &command, kind, &event, &[revision], work)?;
    Ok(())
}
