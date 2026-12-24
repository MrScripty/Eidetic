//! The messages of one run. They are only ever added to, so a server can reuse
//! what it has already read.
use serde_json::{Value, json};

use crate::story_memory::tools::ToolSpec;

/// How the model is asked to call tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallStyle {
    /// The server's own `tool_calls`.
    Native,
    /// One JSON object as the whole reply, for servers without tool calls.
    Json,
}

impl CallStyle {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Json => "json",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Call {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone)]
pub(super) enum Entry {
    User(String),
    /// What the model said, with the calls read from it.
    Assistant {
        text: String,
        calls: Vec<Call>,
    },
    Result {
        call: Call,
        text: String,
    },
}

pub(super) struct Conversation {
    system: String,
    specs: Vec<ToolSpec>,
    entries: Vec<Entry>,
    style: CallStyle,
}

impl Conversation {
    pub fn new(system: String, task: String, specs: Vec<ToolSpec>, style: CallStyle) -> Self {
        Self {
            system,
            specs,
            entries: vec![Entry::User(task)],
            style,
        }
    }

    pub fn style(&self) -> CallStyle {
        self.style
    }

    /// Change how calls are asked for. The whole conversation is written again,
    /// so this happens at most once.
    pub fn use_json(&mut self) {
        self.style = CallStyle::Json;
    }

    pub fn push(&mut self, entry: Entry) {
        self.entries.push(entry);
    }

    pub fn tools(&self) -> Option<Vec<Value>> {
        (self.style == CallStyle::Native).then(|| {
            self.specs
                .iter()
                .map(|spec| {
                    json!({"type": "function", "function": {
                        "name": spec.name,
                        "description": spec.description,
                        "parameters": spec.parameters
                    }})
                })
                .collect()
        })
    }

    pub fn messages(&self) -> Vec<Value> {
        let system = match self.style {
            CallStyle::Native => self.system.clone(),
            CallStyle::Json => self.system.clone() + &self.json_instructions(),
        };
        let mut messages = vec![json!({"role": "system", "content": system})];
        for entry in &self.entries {
            messages.push(match (entry, self.style) {
                (Entry::User(text), _) => json!({"role": "user", "content": text}),
                (Entry::Assistant { text, calls }, CallStyle::Native) if !calls.is_empty() => {
                    let calls: Vec<Value> = calls
                        .iter()
                        .map(|call| {
                            json!({"id": call.id, "type": "function", "function": {
                                "name": call.name, "arguments": call.arguments.to_string()
                            }})
                        })
                        .collect();
                    json!({"role": "assistant", "content": text, "tool_calls": calls})
                }
                (Entry::Assistant { calls, .. }, CallStyle::Json) if !calls.is_empty() => {
                    let calls: Vec<String> = calls
                        .iter()
                        .map(|call| {
                            json!({"arguments": call.arguments, "tool": call.name}).to_string()
                        })
                        .collect();
                    json!({"role": "assistant", "content": calls.join("\n")})
                }
                (Entry::Assistant { text, .. }, _) => {
                    json!({"role": "assistant", "content": text})
                }
                (Entry::Result { call, text }, CallStyle::Native) => {
                    json!({"role": "tool", "tool_call_id": call.id, "content": text})
                }
                (Entry::Result { call, text }, CallStyle::Json) => json!({
                    "role": "user", "content": format!("Result of {}:\n{text}", call.name)
                }),
            });
        }
        messages
    }

    fn json_instructions(&self) -> String {
        let tools: String = self
            .specs
            .iter()
            .map(|spec| {
                format!(
                    "\n{}: {}\n  arguments: {}",
                    spec.name, spec.description, spec.parameters
                )
            })
            .collect();
        format!(
            "\n\nCall one tool per reply. Reply with one JSON object and nothing else, like:\n{{\"arguments\": {{\"scene\": \"S12\"}}, \"tool\": \"scene_brief\"}}\n\nTools:{tools}"
        )
    }
}
