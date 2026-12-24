//! Finding the tool calls in a reply, including those a server failed to parse.
use serde_json::{Map, Value};

use super::conversation::Call;
use crate::ai_backends::chat::ChatReply;

#[derive(Debug, PartialEq)]
pub(super) enum Reading {
    Calls(Vec<Requested>),
    /// The model wrote prose where a call belongs.
    Prose,
    CutOff,
}

#[derive(Debug, PartialEq)]
pub(super) struct Requested {
    pub call: Call,
    /// Set when the arguments could not be read; the tool must not run.
    pub unreadable: Option<String>,
}

pub(super) fn read_reply(reply: &ChatReply, turn: u32, tools: &[&str]) -> Reading {
    let mut calls: Vec<Requested> = reply
        .tool_calls
        .iter()
        .map(|raw| match &raw.arguments {
            // The specification says a string; some servers send the object.
            Value::String(text) if text.trim().is_empty() => ready(&raw.name, Value::Null),
            Value::String(text) => match serde_json::from_str(text) {
                Ok(arguments) => ready(&raw.name, arguments),
                Err(error) => Requested {
                    call: Call {
                        id: String::new(),
                        name: raw.name.clone(),
                        // Sent back as a plain object: a server that parses its
                        // own history would fail on the broken text again.
                        arguments: Value::Object(Map::new()),
                    },
                    unreadable: Some(error.to_string()),
                },
            },
            other => ready(&raw.name, other.clone()),
        })
        .collect();
    for (requested, raw) in calls.iter_mut().zip(&reply.tool_calls) {
        requested.call.id.clone_from(&raw.id);
    }
    if calls.is_empty() {
        calls = calls_in_text(&reply.content, tools)
            .into_iter()
            .map(|(name, arguments)| ready(&name, arguments))
            .collect();
    }
    let mut seen: Vec<String> = Vec::new();
    for (index, requested) in calls.iter_mut().enumerate() {
        let id = &mut requested.call.id;
        if id.is_empty() || seen.contains(id) {
            *id = format!("call_{turn}_{index}");
        }
        seen.push(id.clone());
    }
    match (calls.is_empty(), reply.cut_off) {
        (false, _) => Reading::Calls(calls),
        (true, true) => Reading::CutOff,
        (true, false) => Reading::Prose,
    }
}

fn ready(name: &str, arguments: Value) -> Requested {
    Requested {
        call: Call {
            id: String::new(),
            name: name.to_owned(),
            arguments: match arguments {
                Value::Null => Value::Object(Map::new()),
                other => other,
            },
        },
        unreadable: None,
    }
}

/// Calls left in the text: JSON objects that name a known tool, or the
/// `<function=name><parameter=key>` form. Anything else stays prose, so a story
/// that quotes JSON is not run.
fn calls_in_text(text: &str, tools: &[&str]) -> Vec<(String, Value)> {
    let mut calls = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        rest = &rest[start..];
        let mut values = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
        match values.next() {
            Some(Ok(value)) => {
                rest = &rest[values.byte_offset()..];
                calls.extend(call_in_object(&value, tools));
            }
            _ => rest = &rest[1..],
        }
    }
    if calls.is_empty() {
        calls.extend(
            text.split("<function=")
                .skip(1)
                .filter_map(|part| call_in_tags(part, tools)),
        );
    }
    calls
}

fn call_in_object(value: &Value, tools: &[&str]) -> Option<(String, Value)> {
    let object = value.get("function").filter(|inner| inner.is_object());
    let object = object.unwrap_or(value);
    let name = ["tool", "name", "function"]
        .iter()
        .find_map(|key| object[*key].as_str())
        .filter(|name| tools.contains(name))?;
    let arguments = ["arguments", "parameters", "args"]
        .iter()
        .find_map(|key| object.get(*key))
        .cloned()
        .unwrap_or_default();
    Some((name.to_owned(), arguments))
}

fn call_in_tags(part: &str, tools: &[&str]) -> Option<(String, Value)> {
    let (name, body) = part.split_once('>')?;
    let name = name.trim();
    if !tools.contains(&name) {
        return None;
    }
    let body = body.split("</function>").next().unwrap_or(body);
    let mut arguments = Map::new();
    for parameter in body.split("<parameter=").skip(1) {
        let (key, value) = parameter.split_once('>')?;
        let value = value.split("</parameter>").next().unwrap_or(value).trim();
        // Lists and flags arrive as JSON text; a plain name does not.
        let value = serde_json::from_str(value).unwrap_or_else(|_| Value::from(value));
        arguments.insert(key.trim().to_owned(), value);
    }
    Some((name.to_owned(), Value::Object(arguments)))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const TOOLS: &[&str] = &["look_up", "finish"];

    fn text(content: &str) -> Reading {
        let reply = ChatReply {
            content: content.into(),
            ..ChatReply::default()
        };
        read_reply(&reply, 1, TOOLS)
    }

    #[test]
    fn calls_left_in_the_text_are_found_in_every_known_form() {
        let arguments = json!({"about": ["Mara"], "scene": "S3"});
        for content in [
            r#"{"tool": "look_up", "arguments": {"about": ["Mara"], "scene": "S3"}}"#,
            r#"I'll check. <tool_call>{"name": "look_up", "arguments": {"about": ["Mara"], "scene": "S3"}}</tool_call>"#,
            "```json\n{\"function\": {\"name\": \"look_up\", \"parameters\": {\"about\": [\"Mara\"], \"scene\": \"S3\"}}}\n```",
            "<tool_call><function=look_up>\n<parameter=about>\n[\"Mara\"]\n</parameter>\n<parameter=scene>\nS3\n</parameter>\n</function></tool_call>",
        ] {
            let Reading::Calls(calls) = text(content) else {
                panic!("no call in {content}");
            };
            assert_eq!(calls.len(), 1, "{content}");
            assert_eq!(calls[0].call.name, "look_up");
            assert_eq!(calls[0].call.arguments, arguments, "{content}");
            assert_eq!(calls[0].call.id, "call_1_0");
        }
    }

    #[test]
    fn prose_and_json_that_names_no_tool_are_not_calls() {
        for content in [
            "",
            "Mara opens the door.",
            r#"The note reads {"name": "Mara", "arguments": "none"}."#,
            "{ broken { json",
        ] {
            assert_eq!(text(content), Reading::Prose, "{content}");
        }
    }
}
