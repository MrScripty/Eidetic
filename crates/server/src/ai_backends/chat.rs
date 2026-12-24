//! One whole chat reply with tool calls, for either provider.
use futures::StreamExt;
use reqwest::{RequestBuilder, Response};
use serde_json::{Value, json};

use crate::state::AiConfig;

/// A reply larger than this is a server fault, not something to read.
const MAX_REPLY_BYTES: usize = 4 * 1024 * 1024;

pub(crate) struct ChatRequest<'a> {
    pub messages: &'a [Value],
    /// OpenAI function definitions. Absent: ask for one JSON object instead.
    pub tools: Option<&'a [Value]>,
}

/// A tool call as the server sent it; the arguments may not be valid JSON.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RawToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ChatReply {
    pub content: String,
    pub tool_calls: Vec<RawToolCall>,
    /// The model ran out of room before it finished.
    pub cut_off: bool,
    pub model: String,
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    /// The body exactly as received, for the trace.
    pub raw: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ChatError {
    /// No usable answer from the server at all.
    Unreachable(String),
    /// The server answered with an error. llama.cpp does this when it cannot
    /// parse what the model wrote.
    Refused { status: u16, message: String },
}

/// Whether the server turns a model's tool calls into `tool_calls`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolSupport {
    Yes,
    No,
    /// It does not say. Try, and fall back when it fails.
    Unknown,
}

pub(super) fn body(request: &ChatRequest<'_>, model: &str, config: &AiConfig) -> Value {
    let mut body = json!({
        "model": model,
        "messages": request.messages,
        "stream": false,
        "temperature": config.temperature,
        "max_tokens": config.max_tokens,
    });
    // llama.cpp refuses tools together with a response format.
    match request.tools {
        Some(tools) => body["tools"] = json!(tools),
        None => body["response_format"] = json!({"type": "json_object"}),
    }
    body
}

pub(super) async fn send(request: RequestBuilder) -> Result<ChatReply, ChatError> {
    let unreachable = |error: reqwest::Error| ChatError::Unreachable(error.to_string());
    let response = request.send().await.map_err(unreachable)?;
    let status = response.status();
    let raw = read_body(response).await?;
    if !status.is_success() {
        return Err(ChatError::Refused {
            status: status.as_u16(),
            message: error_message(&raw),
        });
    }
    let body: Value = serde_json::from_str(&raw)
        .map_err(|_| ChatError::Unreachable("the server's reply was not JSON".into()))?;
    // Some gateways report a provider's failure inside a successful reply.
    if body.get("choices").is_none() {
        return Err(ChatError::Refused {
            status: body["error"]["code"].as_u64().unwrap_or(500) as u16,
            message: error_message(&raw),
        });
    }
    Ok(parse(&body, raw))
}

fn parse(body: &Value, raw: String) -> ChatReply {
    let choice = &body["choices"][0];
    let message = &choice["message"];
    let calls = message["tool_calls"].as_array().map(Vec::as_slice);
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    ChatReply {
        content: text(&message["content"]),
        tool_calls: calls
            .unwrap_or_default()
            .iter()
            .map(|call| RawToolCall {
                id: text(&call["id"]),
                name: text(&call["function"]["name"]),
                arguments: call["function"]["arguments"].clone(),
            })
            .collect(),
        cut_off: choice["finish_reason"] == "length",
        model: text(&body["model"]),
        prompt_tokens: body["usage"]["prompt_tokens"].as_u64(),
        completion_tokens: body["usage"]["completion_tokens"].as_u64(),
        raw,
    }
}

async fn read_body(response: Response) -> Result<String, ChatError> {
    let mut stream = response.bytes_stream();
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|error| ChatError::Unreachable(error.to_string()))?;
        if bytes.len() + chunk.len() > MAX_REPLY_BYTES {
            return Err(ChatError::Unreachable(
                "the server's reply was too large".into(),
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn error_message(raw: &str) -> String {
    let body: Value = serde_json::from_str(raw).unwrap_or_default();
    let message = body["error"]["message"]
        .as_str()
        .or_else(|| body["error"].as_str())
        .unwrap_or(raw);
    message.chars().take(500).collect()
}

/// What a `/v1/models` entry says. Pumas reports `tool_calls` for the servings
/// whose parser it chooses, and leaves it out for llama.cpp.
pub(super) fn support_from_models(body: &Value, model: &str) -> ToolSupport {
    let entry = body["data"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|entry| entry["id"] == model);
    match entry.and_then(|entry| entry["tool_calls"]["state"].as_str()) {
        Some("available") => ToolSupport::Yes,
        Some(_) => ToolSupport::No,
        None => ToolSupport::Unknown,
    }
}

/// What llama.cpp's `/props` says about the loaded chat template.
pub(super) fn support_from_props(body: &Value) -> ToolSupport {
    match body["chat_template_caps"]["supports_tools"].as_bool() {
        Some(true) => ToolSupport::Yes,
        Some(false) => ToolSupport::No,
        None => ToolSupport::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_is_believed_about_tools_only_when_it_says_so() {
        let models = json!({"data": [
            {"id": "a", "tool_calls": {"state": "available", "parser": "qwen3_coder"}},
            {"id": "b", "tool_calls": {"state": "unavailable", "reason": "preset_off"}},
            {"id": "c"}
        ]});
        for (model, support) in [
            ("a", ToolSupport::Yes),
            ("b", ToolSupport::No),
            ("c", ToolSupport::Unknown),
            ("missing", ToolSupport::Unknown),
        ] {
            assert_eq!(support_from_models(&models, model), support);
        }
        assert_eq!(support_from_props(&json!({})), ToolSupport::Unknown);
    }
}
