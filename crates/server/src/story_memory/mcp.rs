//! The story tools as an MCP server: one JSON-RPC message per line.
//!
//! The protocol dropped its opening handshake in version 2026-07-28. Clients
//! from before that still send `initialize`, so both forms are answered.
use std::io::{BufRead, Read, Write};
use std::path::Path;

use serde_json::{Value, json};

use super::tools::{StoryTool, StoryTools};

const CURRENT: &str = "2026-07-28";
/// Versions that open with `initialize`, newest first.
const WITH_HANDSHAKE: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const SERVER_KEY: &str = "io.modelcontextprotocol/serverInfo";
/// A longer line is a broken client.
const MAX_LINE_BYTES: u64 = 1024 * 1024;
const INSTRUCTIONS: &str = "Story memory of one Eidetic screenplay. Scenes have handles like S12 and facts have handles like F31. Start with scene_brief.";

const READ_TOOLS: &[StoryTool] = &[
    StoryTool::SceneBrief,
    StoryTool::LookUp,
    StoryTool::FindInScript,
    StoryTool::ReadScene,
    StoryTool::ScenesAffected,
];

/// Answer requests until the input ends.
pub fn serve(
    project: &Path,
    allow_writes: bool,
    mut input: impl BufRead,
    mut output: impl Write,
) -> Result<(), String> {
    let allowed = if allow_writes {
        StoryTool::ALL
    } else {
        READ_TOOLS
    };
    let mut tools = StoryTools::open(project, allowed, uuid::Uuid::new_v4().to_string())?;
    loop {
        let mut line = Vec::new();
        let read = input
            .by_ref()
            .take(MAX_LINE_BYTES)
            .read_until(b'\n', &mut line)
            .map_err(|error| format!("Input could not be read: {error}"))?;
        if read == 0 {
            return Ok(());
        }
        if read as u64 == MAX_LINE_BYTES {
            return Err("A message was longer than 1 MiB.".to_owned());
        }
        if line.trim_ascii().is_empty() {
            continue;
        }
        if let Some(reply) = answer(&mut tools, &line) {
            // A client that has gone away is a normal end.
            if writeln!(output, "{reply}")
                .and_then(|()| output.flush())
                .is_err()
            {
                return Ok(());
            }
        }
    }
}

/// `None` for a notification, which gets no answer.
fn answer(tools: &mut StoryTools, line: &[u8]) -> Option<Value> {
    let failure = |id: Value, code: i32, message: &str, data: Value| {
        let mut error = json!({"code": code, "message": message});
        if !data.is_null() {
            error["data"] = data;
        }
        Some(json!({"jsonrpc": "2.0", "id": id, "error": error}))
    };
    let Ok(message) = serde_json::from_slice::<Value>(line) else {
        return failure(Value::Null, -32700, "The message was not JSON", Value::Null);
    };
    let Some(method) = message["method"].as_str() else {
        let id = message.get("id").cloned().unwrap_or_default();
        return failure(id, -32600, "The message has no method", Value::Null);
    };
    let id = message.get("id")?.clone();
    let params = &message["params"];

    let version = params["_meta"][VERSION_KEY].as_str();
    if let Some(version) = version
        && version != CURRENT
        && !WITH_HANDSHAKE.contains(&version)
    {
        let data = json!({"requested": version, "supported": supported()});
        return failure(id, -32022, "Unsupported protocol version", data);
    }
    let current = version == Some(CURRENT) || method == "server/discover";
    let info = json!({"name": "eidetic-story", "version": env!("CARGO_PKG_VERSION")});
    let mut result = match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or_default();
            let version = WITH_HANDSHAKE
                .iter()
                .find(|version| **version == asked)
                .unwrap_or(&WITH_HANDSHAKE[0]);
            json!({
                "protocolVersion": version, "capabilities": {"tools": {}},
                "serverInfo": info, "instructions": INSTRUCTIONS
            })
        }
        "server/discover" => json!({
            "supportedVersions": supported(), "capabilities": {"tools": {}},
            "instructions": INSTRUCTIONS, "_meta": {SERVER_KEY: info}
        }),
        "ping" => json!({}),
        "tools/list" => json!({"tools": list(tools)}),
        "tools/call" => {
            let Some(name) = params["name"].as_str() else {
                return failure(id, -32602, "tools/call needs a name", Value::Null);
            };
            let reply = tools.call(name, &params["arguments"]);
            json!({
                "content": [{"type": "text", "text": reply.text}], "isError": reply.is_error
            })
        }
        _ => return failure(id, -32601, "Unknown method", Value::Null),
    };
    if current {
        result["resultType"] = "complete".into();
        if matches!(method, "server/discover" | "tools/list") {
            // The list is fixed for as long as this process runs.
            result["ttlMs"] = 3_600_000.into();
            result["cacheScope"] = "private".into();
        }
    }
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

fn supported() -> Vec<&'static str> {
    std::iter::once(CURRENT)
        .chain(WITH_HANDSHAKE.iter().copied())
        .collect()
}

fn list(tools: &StoryTools) -> Vec<Value> {
    tools
        .specs()
        .into_iter()
        .map(|spec| {
            json!({
                "name": spec.name, "description": spec.description,
                "inputSchema": spec.parameters,
                "annotations": {"readOnlyHint": spec.name != StoryTool::RecordFacts.name()}
            })
        })
        .collect()
}
