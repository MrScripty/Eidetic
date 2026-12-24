//! Runs a model with tools until it finishes, runs out of budget or is stopped.
mod conversation;
mod reading;
pub mod service;
mod trace;

use std::collections::HashSet;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::ai_backends::Backend;
use crate::ai_backends::chat::{ChatError, ChatReply, ChatRequest, ToolSupport};
use crate::state::AiConfig;
use crate::story_memory::tools::{StoryTools, ToolReply, ToolSpec};

pub use conversation::CallStyle;
use conversation::{Conversation, Entry};
use reading::{Reading, Requested, read_reply};
pub use trace::Trace;
use trace::{RunEnd, TurnRecord};

const FINISH: &str = "finish";
/// Unreadable native replies in a row before asking for plain JSON instead.
const UNREADABLE_BEFORE_JSON: u32 = 2;

/// Something that owns tools. Calls may block; the loop runs them off the
/// async threads and one at a time.
pub trait ToolHost: Send + 'static {
    fn specs(&self) -> Vec<ToolSpec>;
    fn call(&mut self, name: &str, arguments: &Value) -> ToolReply;
}

impl ToolHost for StoryTools {
    fn specs(&self) -> Vec<ToolSpec> {
        StoryTools::specs(self)
    }

    fn call(&mut self, name: &str, arguments: &Value) -> ToolReply {
        StoryTools::call(self, name, arguments)
    }
}

/// When to stop a model that does not stop itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    pub turns: u32,
    pub calls: u32,
    /// Bad calls, repeats, prose and unreadable replies without a good call between.
    pub errors_in_a_row: u32,
    /// Prompt and reply tokens over the whole run, as the server counts them.
    pub tokens: u64,
    pub time: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            turns: 12,
            calls: 24,
            errors_in_a_row: 4,
            tokens: 150_000,
            time: Duration::from_secs(600),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    Turns,
    Calls,
    Errors,
    Tokens,
    Time,
    /// The conversation no longer fits the model.
    Context,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// The model called `finish`.
    Finished,
    Cancelled,
    /// Whatever was saved stands. The caller carries on without the rest.
    OutOf(Limit),
    /// The server or a tool broke in a way the model cannot fix.
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub end: End,
    /// What the model said when it finished.
    pub summary: Option<String>,
    pub turns: u32,
    pub calls: u32,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    /// Some turns came without a count and were estimated from their length.
    pub tokens_estimated: bool,
    pub call_style: CallStyle,
    /// A tool changed stored data.
    pub changed: bool,
    /// The first reason the trace is incomplete, if it is.
    pub trace_problem: Option<String>,
}

pub struct Task {
    pub system: String,
    pub request: String,
    pub limits: Limits,
}

/// Run to the end. The tools come back unless a tool call crashed.
pub(crate) async fn run<H: ToolHost>(
    backend: &Backend,
    config: &AiConfig,
    task: Task,
    tools: H,
    mut cancel: watch::Receiver<bool>,
    trace: Option<Trace>,
) -> (Outcome, Option<H>) {
    let started = Instant::now();
    let deadline = started + task.limits.time;
    let style = tokio::select! {
        support = backend.tool_support(config) => match support {
            ToolSupport::No => CallStyle::Json,
            ToolSupport::Yes | ToolSupport::Unknown => CallStyle::Native,
        },
        () = cancelled(&mut cancel) => CallStyle::Native,
        () = tokio::time::sleep_until(deadline) => CallStyle::Native,
    };
    let mut specs = tools.specs();
    specs.push(finish_spec());
    let mut run = Run {
        names: specs.iter().map(|spec| spec.name).collect(),
        conversation: Conversation::new(task.system, task.request.clone(), specs, style),
        limits: task.limits,
        tools: Some(tools),
        answered: HashSet::new(),
        errors: 0,
        unreadable: 0,
        sent: 0,
        model: String::new(),
        outcome: Outcome {
            end: End::Finished,
            summary: None,
            turns: 0,
            calls: 0,
            prompt_tokens: 0,
            completion_tokens: 0,
            tokens_estimated: false,
            call_style: style,
            changed: false,
            trace_problem: None,
        },
        trace,
    };
    if let Some(trace) = &run.trace {
        run.outcome.trace_problem = trace.start(task.request).await.err();
    }
    let end = loop {
        if let Some(end) = run.turn(backend, config, &mut cancel, deadline).await {
            break end;
        }
    };
    run.outcome.end = end;
    run.outcome.call_style = run.conversation.style();
    if let Some(trace) = &run.trace {
        let outcome = &run.outcome;
        let end = RunEnd {
            outcome: match &outcome.end {
                End::Finished => "finished".into(),
                End::Cancelled => "cancelled".into(),
                End::OutOf(limit) => format!("out of {limit:?}").to_lowercase(),
                End::Failed(reason) => format!("failed: {reason}"),
            },
            summary: outcome.summary.clone(),
            model: run.model.clone(),
            turns: outcome.turns,
            calls: outcome.calls,
            prompt_tokens: outcome.prompt_tokens,
            completion_tokens: outcome.completion_tokens,
            tokens_estimated: outcome.tokens_estimated,
        };
        let problem = trace.finish(end).await.err();
        run.outcome.trace_problem = run.outcome.trace_problem.or(problem);
    }
    (run.outcome, run.tools)
}

struct Run<H> {
    names: Vec<&'static str>,
    conversation: Conversation,
    limits: Limits,
    /// Out only while a call runs.
    tools: Option<H>,
    /// Calls answered since the stored data last changed.
    answered: HashSet<String>,
    errors: u32,
    unreadable: u32,
    /// Messages already in the trace.
    sent: usize,
    model: String,
    outcome: Outcome,
    trace: Option<Trace>,
}

impl<H: ToolHost> Run<H> {
    /// One request and everything it leads to. `Some` ends the run.
    async fn turn(
        &mut self,
        backend: &Backend,
        config: &AiConfig,
        cancel: &mut watch::Receiver<bool>,
        deadline: Instant,
    ) -> Option<End> {
        if *cancel.borrow() {
            return Some(End::Cancelled);
        }
        let used = self.outcome.prompt_tokens + self.outcome.completion_tokens;
        for (over, limit) in [
            (Instant::now() >= deadline, Limit::Time),
            (self.outcome.turns >= self.limits.turns, Limit::Turns),
            (self.outcome.calls >= self.limits.calls, Limit::Calls),
            (used >= self.limits.tokens, Limit::Tokens),
            (self.errors >= self.limits.errors_in_a_row, Limit::Errors),
        ] {
            if over {
                return Some(End::OutOf(limit));
            }
        }
        self.outcome.turns += 1;
        let turn = self.outcome.turns;
        if turn > 1 && turn == self.limits.turns {
            self.say("This is your last turn. Call finish now.");
        }

        let messages = self.conversation.messages();
        let tools = self.conversation.tools();
        let request = ChatRequest {
            messages: &messages,
            tools: tools.as_deref(),
        };
        let asked = Instant::now();
        let reply = tokio::select! {
            reply = backend.chat(&request, config) => reply,
            () = cancelled(cancel) => return Some(End::Cancelled),
            () = tokio::time::sleep_until(deadline) => return Some(End::OutOf(Limit::Time)),
        };
        let mut record = TurnRecord {
            turn,
            call_style: self.conversation.style().as_str(),
            first_message: self.sent,
            messages: messages[self.sent..].to_vec(),
            tools: if self.sent == 0 { tools } else { None },
            elapsed_ms: asked.elapsed().as_millis() as u64,
            ..TurnRecord::default()
        };
        self.sent = messages.len();

        let end = match reply {
            Ok(reply) => {
                self.count(&reply, &messages, &mut record);
                self.act(&reply, turn, cancel, &mut record).await
            }
            Err(error) => {
                record.raw_reply = match &error {
                    ChatError::Unreachable(message) => message.clone(),
                    ChatError::Refused { status, message } => format!("HTTP {status}: {message}"),
                };
                self.recover(error)
            }
        };
        if let Some(trace) = &self.trace {
            let problem = trace.turn(record).await.err();
            self.outcome.trace_problem = self.outcome.trace_problem.take().or(problem);
        }
        end
    }

    fn count(&mut self, reply: &ChatReply, messages: &[Value], record: &mut TurnRecord) {
        let estimate = |text: usize| (text as u64).div_ceil(4);
        let prompt = reply.prompt_tokens.unwrap_or_else(|| {
            estimate(
                messages
                    .iter()
                    .map(|message| message.to_string().len())
                    .sum(),
            )
        });
        let completion = reply
            .completion_tokens
            .unwrap_or_else(|| estimate(reply.raw.len()));
        self.outcome.tokens_estimated |=
            reply.prompt_tokens.is_none() || reply.completion_tokens.is_none();
        self.outcome.prompt_tokens += prompt;
        self.outcome.completion_tokens += completion;
        if !reply.model.is_empty() {
            self.model.clone_from(&reply.model);
        }
        record.raw_reply.clone_from(&reply.raw);
        record.model.clone_from(&reply.model);
        record.prompt_tokens = reply.prompt_tokens;
        record.completion_tokens = reply.completion_tokens;
    }

    async fn act(
        &mut self,
        reply: &ChatReply,
        turn: u32,
        cancel: &mut watch::Receiver<bool>,
        record: &mut TurnRecord,
    ) -> Option<End> {
        let requested = match read_reply(reply, turn, &self.names) {
            Reading::Calls(requested) => requested,
            problem => {
                self.errors += 1;
                self.conversation.push(Entry::Assistant {
                    text: reply.content.clone(),
                    calls: Vec::new(),
                });
                self.say(if problem == Reading::CutOff {
                    "Your reply was cut off before it had a tool call. Keep it short and call one tool."
                } else {
                    "That was text, not a tool call. Call a tool. If you are done, call finish with a short summary."
                });
                return None;
            }
        };
        self.unreadable = 0;
        self.conversation.push(Entry::Assistant {
            text: reply.content.clone(),
            calls: requested.iter().map(|item| item.call.clone()).collect(),
        });
        let mut finished = None;
        let mut any_error = false;
        // Every call needs a result, or the next request is refused.
        for Requested { call, unreadable } in requested {
            let (text, is_error) = if *cancel.borrow() {
                ("Not run: the writer stopped this.".to_owned(), true)
            } else if let Some(problem) = unreadable {
                (
                    format!(
                        "The arguments for {} were not valid JSON ({problem}). Send the call again with one JSON object.",
                        call.name
                    ),
                    true,
                )
            } else if call.name == FINISH {
                finished = Some(call.arguments["summary"].as_str().map(str::to_owned));
                ("Finished.".to_owned(), false)
            } else if self.outcome.calls >= self.limits.calls {
                ("Not run: no calls are left. Call finish.".to_owned(), true)
            } else {
                self.outcome.calls += 1;
                match self.use_tool(&call).await {
                    Ok(answer) => answer,
                    Err(reason) => return Some(End::Failed(reason)),
                }
            };
            any_error |= is_error;
            self.errors = if is_error { self.errors + 1 } else { 0 };
            record
                .results
                .push(json!({"call": call.name, "arguments": call.arguments, "error": is_error, "text": text}));
            self.conversation.push(Entry::Result { call, text });
        }
        match finished {
            // A model that sends its last writes and finish together must hear
            // that a write was refused.
            Some(_) if any_error && !*cancel.borrow() => {
                self.say(
                    "Not finished yet: a call above failed. Correct it, or call finish alone.",
                );
                None
            }
            Some(summary) => {
                self.outcome.summary = summary;
                Some(End::Finished)
            }
            None => None,
        }
    }

    async fn use_tool(&mut self, call: &conversation::Call) -> Result<(String, bool), String> {
        // Object keys are sorted, so the same arguments give the same text.
        let key = format!("{} {}", call.name, call.arguments);
        if self.answered.contains(&key) {
            return Ok((
                format!(
                    "You already sent this exact {} call and nothing has changed since; its result is above. Use it, ask something else, or call finish.",
                    call.name
                ),
                true,
            ));
        }
        let Some(mut tools) = self.tools.take() else {
            return Err("the tools are gone".to_owned());
        };
        let (name, arguments) = (call.name.clone(), call.arguments.clone());
        let (tools, reply) = tokio::task::spawn_blocking(move || {
            let reply = tools.call(&name, &arguments);
            (tools, reply)
        })
        .await
        .map_err(|_| format!("the {} tool crashed", call.name))?;
        self.tools = Some(tools);
        if reply.changed {
            self.outcome.changed = true;
            self.answered.clear();
        }
        if !reply.is_error {
            self.answered.insert(key);
        }
        Ok((reply.text, reply.is_error))
    }

    /// Decide what a failed request means. `None` tries again.
    fn recover(&mut self, error: ChatError) -> Option<End> {
        let (status, message) = match error {
            ChatError::Unreachable(message) => return Some(End::Failed(message)),
            ChatError::Refused { status, message } => (status, message),
        };
        let lower = message.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
        if has(&[
            "context size",
            "context length",
            "context window",
            "exceed_context",
        ]) {
            return Some(End::OutOf(Limit::Context));
        }
        let native = self.conversation.style() == CallStyle::Native;
        let refuses_tools =
            lower.contains("tool") && has(&["support", "jinja", "not enabled", "requires"]);
        if native && refuses_tools {
            self.switch_to_json();
            return None;
        }
        if !matches!(status, 400 | 422 | 500) {
            return Some(End::Failed(format!(
                "the model server said {status}: {message}"
            )));
        }
        // The server could not parse what the model wrote. The same prompt may
        // give the same bad reply, so say something new.
        self.errors += 1;
        self.unreadable += 1;
        if native && self.unreadable >= UNREADABLE_BEFORE_JSON {
            self.switch_to_json();
        } else {
            self.say("Your last reply could not be read as a tool call. Send one tool call with complete JSON arguments.");
        }
        if self.errors >= self.limits.errors_in_a_row {
            return Some(End::Failed(format!(
                "the model server said {status}: {message}"
            )));
        }
        None
    }

    fn switch_to_json(&mut self) {
        self.conversation.use_json();
        self.unreadable = 0;
        self.sent = 0;
    }

    fn say(&mut self, text: &str) {
        self.conversation.push(Entry::User(text.to_owned()));
    }
}

fn finish_spec() -> ToolSpec {
    ToolSpec {
        name: FINISH,
        description: "Call this when you are done.".to_owned(),
        parameters: json!({
            "type": "object", "additionalProperties": false,
            "properties": {"summary": {"type": "string", "description": "What you did, in a sentence or two"}},
            "required": ["summary"]
        }),
    }
}

/// Resolves when the run is stopped. A dropped sender can no longer stop it.
async fn cancelled(cancel: &mut watch::Receiver<bool>) {
    if cancel.wait_for(|stop| *stop).await.is_err() {
        std::future::pending::<()>().await;
    }
}

#[cfg(test)]
mod tests;
