use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use super::*;
use crate::state::BackendType;
use crate::story_memory::tools::StoryTool;

/// A model server that plays a script over real HTTP and keeps what it was sent.
struct Server {
    config: AiConfig,
    requests: Arc<Mutex<Vec<Value>>>,
}

type Reply = (u16, Value);

impl Server {
    /// `props` answers `/props`; the last reply repeats when the script runs out.
    fn play(props: Value, script: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let config = AiConfig {
            backend_type: BackendType::LlamaCpp,
            model: "fake".into(),
            base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
            ..AiConfig::default()
        };
        let requests = Arc::new(Mutex::new(Vec::new()));
        let kept = requests.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let Some((head, body)) = read_request(&mut stream) else {
                    continue;
                };
                let (status, reply) = if head.starts_with("GET /props") {
                    (200, props.clone())
                } else if head.starts_with("GET ") {
                    (200, json!({"data": [{"id": "fake"}]}))
                } else {
                    let mut kept = kept.lock().unwrap();
                    kept.push(serde_json::from_slice(&body).unwrap());
                    script[(kept.len() - 1).min(script.len() - 1)].clone()
                };
                if status == 0 {
                    // Never answer, as a stuck model would not.
                    std::thread::sleep(Duration::from_secs(5));
                    continue;
                }
                let reply = reply.to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                );
            }
        });
        Self { config, requests }
    }

    fn native(script: Vec<Reply>) -> Self {
        Self::play(
            json!({"chat_template_caps": {"supports_tools": true}}),
            script,
        )
    }

    fn sent(&self) -> Vec<Value> {
        self.requests.lock().unwrap().clone()
    }

    async fn run(&self, limits: Limits) -> (Outcome, Notebook) {
        let (_keep, cancel) = watch::channel(false);
        self.run_until(limits, cancel).await
    }

    async fn run_until(
        &self,
        limits: Limits,
        cancel: watch::Receiver<bool>,
    ) -> (Outcome, Notebook) {
        let task = Task {
            system: "Rules.".into(),
            request: "Plan S3.".into(),
            limits,
        };
        let backend = Backend::from_config(&self.config);
        let (outcome, tools) = run(
            &backend,
            &self.config,
            task,
            Notebook::default(),
            cancel,
            None,
        )
        .await;
        (outcome, tools.unwrap())
    }
}

fn read_request(stream: &mut impl Read) -> Option<(String, Vec<u8>)> {
    let mut bytes = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        let count = stream.read(&mut buffer).ok().filter(|count| *count > 0)?;
        bytes.extend_from_slice(&buffer[..count]);
        let Some(end) = bytes.windows(4).position(|part| part == b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&bytes[..end]).into_owned();
        let length: usize = head
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse().ok())?
            })
            .unwrap_or(0);
        if bytes.len() >= end + 4 + length {
            return Some((head, bytes[end + 4..].to_vec()));
        }
    }
}

/// Two tools: `look_up` needs a scene, `write` changes something.
#[derive(Default)]
struct Notebook {
    calls: Vec<String>,
}

impl ToolHost for Notebook {
    fn specs(&self) -> Vec<ToolSpec> {
        ["look_up", "write"]
            .map(|name| ToolSpec {
                name,
                description: "A tool.".into(),
                parameters: json!({"type": "object"}),
            })
            .to_vec()
    }

    fn call(&mut self, name: &str, arguments: &Value) -> ToolReply {
        self.calls.push(format!("{name} {arguments}"));
        let missing = name == "look_up" && arguments.get("scene").is_none();
        ToolReply {
            text: if missing {
                "look_up needs \"scene\". Send it like {\"scene\": \"S12\"}.".into()
            } else {
                "Mara is at Old Pier.".into()
            },
            is_error: missing,
            changed: name == "write",
        }
    }
}

fn reply(message: Value, finish_reason: &str) -> Reply {
    (
        200,
        json!({
            "model": "fake-8b",
            "choices": [{"message": message, "finish_reason": finish_reason}],
            "usage": {"prompt_tokens": 100, "completion_tokens": 10}
        }),
    )
}

fn call(name: &str, arguments: &str) -> Reply {
    calls(&[(name, arguments)])
}

fn calls(items: &[(&str, &str)]) -> Reply {
    let calls: Vec<Value> = items
        .iter()
        .enumerate()
        .map(|(index, (name, arguments))| {
            json!({"id": format!("c{index}"), "type": "function",
                   "function": {"name": name, "arguments": arguments}})
        })
        .collect();
    reply(json!({"content": null, "tool_calls": calls}), "tool_calls")
}

fn text(content: &str) -> Reply {
    reply(json!({"content": content}), "stop")
}

fn done() -> Reply {
    call("finish", r#"{"summary": "Planned it."}"#)
}

fn last_message(request: &Value) -> &Value {
    request["messages"].as_array().unwrap().last().unwrap()
}

#[tokio::test]
async fn a_run_calls_tools_finishes_and_only_ever_adds_messages() {
    let server = Server::native(vec![
        call("look_up", r#"{"scene": "S3"}"#),
        calls(&[("write", r#"{"a": 1}"#), ("look_up", r#"{"scene": "S3"}"#)]),
        done(),
    ]);
    let (outcome, tools) = server.run(Limits::default()).await;
    assert_eq!(outcome.end, End::Finished);
    assert_eq!(outcome.summary.as_deref(), Some("Planned it."));
    assert_eq!((outcome.turns, outcome.calls), (3, 3));
    assert_eq!(
        (outcome.prompt_tokens, outcome.completion_tokens),
        (300, 30)
    );
    assert!(outcome.changed && !outcome.tokens_estimated);
    // The write in between makes the same read worth repeating.
    assert_eq!(tools.calls.len(), 3);

    let sent = server.sent();
    for pair in sent.windows(2) {
        let (before, after) = (
            pair[0]["messages"].as_array(),
            pair[1]["messages"].as_array(),
        );
        let (before, after) = (before.unwrap(), after.unwrap());
        assert_eq!(before[..], after[..before.len()]);
        assert_eq!(pair[0]["tools"], pair[1]["tools"]);
    }
    let messages = sent[2]["messages"].as_array().unwrap();
    // Two calls, two results, each tied to its call.
    assert_eq!(messages[4]["tool_calls"][1]["id"], "c1");
    assert_eq!(messages[6]["tool_call_id"], "c1");
    assert!(sent[0].get("response_format").is_none());
}

#[tokio::test]
async fn empty_and_dropped_arguments_come_back_as_errors_the_model_can_fix() {
    let server = Server::native(vec![
        call("look_up", "{}"),
        call("look_up", ""),
        call("look_up", r#"{"about": ["Mara"]}"#),
        call("look_up", r#"{"scene": "S3"}"#),
        done(),
    ]);
    let (outcome, tools) = server.run(Limits::default()).await;
    assert_eq!(outcome.end, End::Finished);
    assert_eq!(tools.calls[0], "look_up {}");
    let sent = server.sent();
    for request in &sent[1..4] {
        let message = last_message(request);
        assert_eq!(message["role"], "tool");
        assert!(
            message["content"]
                .as_str()
                .unwrap()
                .contains("needs \"scene\"")
        );
    }
}

#[tokio::test]
async fn broken_json_is_reported_and_never_sent_back_to_the_server() {
    let server = Server::native(vec![call("look_up", r#"{"scene": "S3"#), done()]);
    let (outcome, tools) = server.run(Limits::default()).await;
    assert_eq!(outcome.end, End::Finished);
    assert!(tools.calls.is_empty());
    let sent = server.sent();
    let message = last_message(&sent[1])["content"].as_str().unwrap();
    assert!(message.contains("not valid JSON") && message.contains("one JSON object"));
    assert_eq!(
        sent[1]["messages"][2]["tool_calls"][0]["function"]["arguments"],
        "{}"
    );
}

#[tokio::test]
async fn prose_gets_a_nudge_and_calls_hidden_in_text_are_run() {
    let server = Server::native(vec![
        text("I think Mara should go to the pier."),
        text("<tool_call>{\"name\": \"look_up\", \"arguments\": {\"scene\": \"S3\"}}</tool_call>"),
        reply(json!({"content": "A very long"}), "length"),
        done(),
    ]);
    let (outcome, tools) = server.run(Limits::default()).await;
    assert_eq!(outcome.end, End::Finished);
    assert_eq!(tools.calls, [r#"look_up {"scene":"S3"}"#]);
    let sent = server.sent();
    assert!(
        last_message(&sent[1])["content"]
            .as_str()
            .unwrap()
            .contains("not a tool call")
    );
    assert!(
        last_message(&sent[3])["content"]
            .as_str()
            .unwrap()
            .contains("cut off")
    );
}

#[tokio::test]
async fn a_server_that_cannot_parse_the_model_moves_the_run_to_plain_json() {
    let unreadable = (
        500,
        json!({"error": {"message": "Failed to parse input at pos 12"}}),
    );
    let server = Server::native(vec![
        call("look_up", r#"{"scene": "S3"}"#),
        unreadable.clone(),
        unreadable,
        text(r#"{"tool": "write", "arguments": {"a": 1}}"#),
        text(r#"{"tool": "finish", "arguments": {"summary": "Done."}}"#),
    ]);
    let (outcome, tools) = server.run(Limits::default()).await;
    assert_eq!(outcome.end, End::Finished);
    assert_eq!(outcome.call_style, CallStyle::Json);
    assert_eq!(tools.calls.len(), 2);
    let sent = server.sent();
    assert!(
        last_message(&sent[2])["content"]
            .as_str()
            .unwrap()
            .contains("could not be read")
    );
    let plain = &sent[3];
    assert!(plain.get("tools").is_none());
    assert_eq!(plain["response_format"]["type"], "json_object");
    assert!(
        plain["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("look_up: A tool.")
    );
    // The earlier native call is retold without any tool messages.
    for message in plain["messages"].as_array().unwrap() {
        assert_ne!(message["role"], "tool");
        assert!(message.get("tool_calls").is_none());
    }
}

#[tokio::test]
async fn a_server_without_tools_gets_plain_json_from_the_start() {
    let script = vec![text(
        r#"{"tool": "finish", "arguments": {"summary": "Done."}}"#,
    )];
    let stated = Server::play(
        json!({"chat_template_caps": {"supports_tools": false}}),
        script.clone(),
    );
    let (outcome, _) = stated.run(Limits::default()).await;
    assert_eq!((outcome.end, outcome.turns), (End::Finished, 1));
    assert!(stated.sent()[0].get("tools").is_none());

    let refusal = (
        500,
        json!({"error": {"message": "tools param requires --jinja flag"}}),
    );
    let refuses = Server::play(json!({}), [vec![refusal], script].concat());
    let (outcome, _) = refuses.run(Limits::default()).await;
    assert_eq!((outcome.end, outcome.turns), (End::Finished, 2));
    assert!(refuses.sent()[0].get("tools").is_some());
}

#[tokio::test]
async fn a_repeated_call_gets_a_notice_and_a_stuck_model_is_stopped() {
    let server = Server::native(vec![call("look_up", r#"{"scene": "S3"}"#)]);
    let (outcome, tools) = server.run(Limits::default()).await;
    assert_eq!(outcome.end, End::OutOf(Limit::Errors));
    assert_eq!(tools.calls.len(), 1);
    let sent = server.sent();
    assert!(
        last_message(&sent[2])["content"]
            .as_str()
            .unwrap()
            .contains("already sent this exact")
    );
}

#[tokio::test]
async fn finishing_waits_until_a_refused_call_is_dealt_with() {
    let server = Server::native(vec![
        calls(&[("look_up", "{}"), ("finish", r#"{"summary": "Too soon"}"#)]),
        done(),
    ]);
    let (outcome, _) = server.run(Limits::default()).await;
    assert_eq!((outcome.end, outcome.turns), (End::Finished, 2));
    assert_eq!(outcome.summary.as_deref(), Some("Planned it."));
}

#[tokio::test]
async fn every_budget_ends_the_run() {
    let busy = |index: u32| call("look_up", &format!(r#"{{"n": {index}, "scene": "S3"}}"#));
    for (limits, limit) in [
        (
            Limits {
                turns: 3,
                ..Limits::default()
            },
            Limit::Turns,
        ),
        (
            Limits {
                calls: 3,
                ..Limits::default()
            },
            Limit::Calls,
        ),
        (
            Limits {
                tokens: 250,
                ..Limits::default()
            },
            Limit::Tokens,
        ),
    ] {
        let server = Server::native((0..20).map(busy).collect());
        let (outcome, _) = server.run(limits).await;
        assert_eq!((outcome.end, outcome.turns), (End::OutOf(limit), 3));
        if limit == Limit::Turns {
            let sent = server.sent();
            assert!(
                last_message(&sent[2])["content"]
                    .as_str()
                    .unwrap()
                    .contains("last turn")
            );
        }
    }
    let slow = Server::native(vec![(0, json!(null))]);
    let limits = Limits {
        time: Duration::from_millis(300),
        ..Limits::default()
    };
    let (outcome, _) = slow.run(limits).await;
    assert_eq!(outcome.end, End::OutOf(Limit::Time));

    let full = (
        400,
        json!({"error": {"message": "the request exceeds the available context size"}}),
    );
    let (outcome, _) = Server::native(vec![full]).run(Limits::default()).await;
    assert_eq!(outcome.end, End::OutOf(Limit::Context));
}

#[tokio::test]
async fn stopping_works_while_the_model_is_thinking() {
    let server = Server::native(vec![(0, json!(null))]);
    let (stop, cancel) = watch::channel(false);
    let stopper = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        stop.send(true).unwrap();
    };
    let started = Instant::now();
    let ((outcome, _), ()) = tokio::join!(server.run_until(Limits::default(), cancel), stopper);
    assert_eq!(outcome.end, End::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(4));
}

#[tokio::test]
async fn a_server_fault_the_model_cannot_fix_ends_the_run_with_its_message() {
    let server = Server::native(vec![(401, json!({"error": {"message": "bad key"}}))]);
    let (outcome, _) = server.run(Limits::default()).await;
    let End::Failed(reason) = outcome.end else {
        panic!();
    };
    assert!(reason.contains("bad key"));
}

/// The whole path: a project, a brief, real tools, a saved fact and the trace.
#[tokio::test]
async fn a_scene_task_saves_facts_and_a_complete_trace() {
    use crate::story_memory::tests::{Kind, Story, Writer, draft, node};

    let mut story = Story::new(4);
    story.notes(3, "Mara confronts Teo.");
    let mut waits = draft("mara", Kind::Location, "Old Pier", 1);
    waits.until_scene = Some(node(4));
    let given = story.set(Writer, waits);
    let server = Server::native(vec![
        call(
            "record_facts",
            r#"{"scene": "S3", "facts": [{"about": "Mara", "kind": "location", "value": "Cellar"}, {"about": "Teo", "kind": "restraint", "value": "tied to a chair"}]}"#,
        ),
        done(),
    ]);
    let state = crate::state::AppState::new().await;
    *state.project.lock() = Some(eidetic_core::Template::MultiCam.build_project("Loop"));
    state.project_database.set_active_path(story.path.clone());
    *state.ai_config.lock() = server.config.clone();
    let mut events = state.events_tx.subscribe();
    let (_keep, cancel) = watch::channel(false);
    let result = service::run_scene_task(
        &state,
        service::SceneTask {
            node: node(3),
            request: "List the facts this scene sets.".into(),
            tools: StoryTool::PLANNERS,
            limits: Limits::default(),
        },
        cancel,
    )
    .await
    .unwrap();
    assert_eq!(result.outcome.end, End::Finished);
    assert_eq!(result.outcome.trace_problem, None);
    assert_eq!(result.given, [given]);
    assert!(matches!(
        events.try_recv(),
        Ok(crate::state::ServerEvent::BibleChanged)
    ));
    // The writer's fact stands and the invented one reaches the next scene.
    assert_eq!(story.true_at(4, "mara"), ["Mara Voss is at Old Pier"]);
    assert_eq!(
        story.true_at(4, "teo"),
        ["Teo Lind, restraint: tied to a chair"]
    );

    let (outcome, model, turns, calls): (String, String, u32, u32) = story
        .conn
        .query_row(
            "SELECT outcome, model, turns, calls FROM agent_loop_runs WHERE id = ?1",
            [&result.run_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!((outcome.as_str(), model.as_str()), ("finished", "fake-8b"));
    assert_eq!((turns, calls), (2, 1));
    let rows: Vec<(u32, String, Option<String>, String)> = story
        .conn
        .prepare("SELECT first_message, messages_json, tools_json, raw_reply FROM agent_loop_turns ORDER BY turn")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    // Joined up, the turns give back the last request in full.
    let mut messages: Vec<Value> = Vec::new();
    for (first, added, _, _) in &rows {
        assert_eq!(*first as usize, messages.len());
        messages.extend(serde_json::from_str::<Vec<Value>>(added).unwrap());
    }
    assert_eq!(json!(messages), server.sent()[1]["messages"]);
    assert!(rows[0].2.is_some() && rows[1].2.is_none());
    assert!(rows[1].3.contains("Planned it."));
    let request = messages[1]["content"].as_str().unwrap();
    assert!(request.starts_with("S3 Scene 3") && request.ends_with("this scene sets."));
}
