use serde_json::{Value, json};

use super::*;
use crate::story_memory::mcp::serve;

fn talk(story: &Story, allow_writes: bool, messages: &[Value]) -> Vec<Value> {
    let input: String = messages
        .iter()
        .map(|message| format!("{message}\n"))
        .collect();
    let mut output = Vec::new();
    serve(&story.path, allow_writes, input.as_bytes(), &mut output).unwrap();
    String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn ask(id: u32, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

#[test]
fn a_client_with_a_handshake_reads_while_the_app_has_the_project_open() {
    let mut story = Story::new(3);
    story.set(Writer, holds("mara", "key", 1));
    let brief = json!({"name": "scene_brief", "arguments": {"scene": "S2"}});
    let write = json!({"name": "record_facts", "arguments": {"scene": "S1", "facts": []}});
    let replies = talk(
        &story,
        false,
        &[
            ask(
                1,
                "initialize",
                json!({"protocolVersion": "2025-06-18", "capabilities": {}}),
            ),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            ask(2, "tools/list", json!({})),
            ask(3, "tools/call", brief),
            ask(4, "tools/call", write),
            ask(5, "resources/list", json!({})),
        ],
    );
    assert_eq!(replies.len(), 5);
    assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
    assert!(replies[0]["result"].get("resultType").is_none());
    let tools = replies[1]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 5);
    assert!(
        tools
            .iter()
            .all(|tool| tool["annotations"]["readOnlyHint"] == true)
    );
    let text = replies[2]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.starts_with("S2 Scene 2"));
    assert_eq!(replies[3]["result"]["isError"], true);
    assert_eq!(replies[4]["error"]["code"], -32601);
}

#[test]
fn a_client_without_a_handshake_names_its_version_on_each_request() {
    let story = Story::new(3);
    let meta =
        |version: &str| json!({"_meta": {"io.modelcontextprotocol/protocolVersion": version}});
    let mut call = meta("2026-07-28");
    call["name"] = "record_facts".into();
    call["arguments"] =
        json!({"scene": "S1", "facts": [{"about": "Teo", "kind": "life", "value": "dead"}]});
    let replies = talk(
        &story,
        true,
        &[
            ask(1, "server/discover", meta("2026-07-28")),
            ask(2, "tools/list", meta("2026-07-28")),
            ask(3, "tools/call", call),
            ask(4, "tools/list", meta("1999-01-01")),
        ],
    );
    assert_eq!(replies[0]["result"]["supportedVersions"][0], "2026-07-28");
    for reply in &replies[..2] {
        assert_eq!(reply["result"]["resultType"], "complete");
        assert_eq!(reply["result"]["cacheScope"], "private");
    }
    assert_eq!(replies[1]["result"]["tools"].as_array().unwrap().len(), 6);
    assert_eq!(replies[2]["result"]["isError"], false);
    assert_eq!(story.true_at(2, "teo"), ["Teo Lind is dead"]);
    assert_eq!(replies[3]["error"]["code"], -32022);
}

#[test]
fn reads_neither_wait_for_nor_see_a_write_in_progress() {
    let mut story = Story::new(3);
    let fact = story.set(Writer, draft("mara", Kind::Life, "alive", 0));
    story
        .conn
        .execute_batch("BEGIN IMMEDIATE; UPDATE story_facts SET value_text = 'dead'")
        .unwrap();
    let look = json!({"name": "look_up", "arguments": {"about": ["Mara"], "scene": "S2"}});
    let replies = talk(&story, false, &[ask(1, "tools/call", look)]);
    story.conn.execute_batch("ROLLBACK").unwrap();
    let text = replies[0]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains(&format!("F{fact} Mara Voss is alive")),
        "{text}"
    );
}
