//! A model server that answers planning calls and prose from two scripts.
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::world::World;
use crate::state::AiConfig;

#[derive(Default)]
struct Script {
    plans: VecDeque<(u16, Value)>,
    prose: VecDeque<String>,
    requests: Vec<Value>,
    /// What `/props` says the server holds.
    context: Option<usize>,
}

pub(super) struct Model {
    script: Arc<Mutex<Script>>,
    held: Arc<(Mutex<bool>, Condvar)>,
}

impl Model {
    /// Serve one world. Planning calls past the script finish at once.
    pub fn serve(
        world: &World,
        plans: impl IntoIterator<Item = (u16, Value)>,
        prose: &[&str],
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        *world.state.ai_config.lock() = AiConfig {
            base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
            model: "synthetic".into(),
            ..AiConfig::default()
        };
        let model = Self {
            script: Arc::new(Mutex::new(Script {
                plans: plans.into_iter().collect(),
                prose: prose.iter().map(|text| (*text).to_owned()).collect(),
                ..Script::default()
            })),
            held: Arc::default(),
        };
        let (script, held) = (model.script.clone(), model.held.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (script, held) = (script.clone(), held.clone());
                std::thread::spawn(move || answer(stream.unwrap(), &script, &held));
            }
        });
        model
    }

    pub fn add(&self, plans: impl IntoIterator<Item = (u16, Value)>, prose: &[&str]) {
        let mut script = self.script.lock().unwrap();
        script.plans = plans.into_iter().collect();
        script
            .prose
            .extend(prose.iter().map(|text| (*text).to_owned()));
    }

    pub fn holds(&self, context: usize) {
        self.script.lock().unwrap().context = Some(context);
    }

    /// Keep prose answers back until `release`.
    pub fn hold(&self) {
        *self.held.0.lock().unwrap() = true;
    }

    pub fn release(&self) {
        *self.held.0.lock().unwrap() = false;
        self.held.1.notify_all();
    }

    fn sent(&self, prose: bool) -> Vec<String> {
        let script = self.script.lock().unwrap();
        script
            .requests
            .iter()
            .filter(|request| (request["stream"] == true) == prose)
            .map(|request| {
                request["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|message| message["content"].as_str().unwrap_or_default())
                    .collect::<Vec<_>>()
                    .join("\n\n")
            })
            .collect()
    }

    /// The system and user text of each request for prose.
    pub fn prose(&self) -> Vec<String> {
        self.sent(true)
    }

    /// Every message of each planning request.
    pub fn plans(&self) -> Vec<String> {
        self.sent(false)
    }

    pub async fn asked_for_prose(&self, count: usize) {
        tokio::time::timeout(Duration::from_secs(60), async {
            while self.prose().len() < count {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("prose is asked for");
    }
}

fn answer(mut stream: TcpStream, script: &Mutex<Script>, held: &(Mutex<bool>, Condvar)) {
    let Some((head, body)) = read(&mut stream) else {
        return;
    };
    let (status, kind, reply) = if head.starts_with("GET /props") {
        let caps = json!({
            "chat_template_caps": {"supports_tools": true},
            "default_generation_settings": {"n_ctx": script.lock().unwrap().context}
        });
        (200, "application/json", caps.to_string())
    } else if head.starts_with("GET ") {
        let models = json!({"data": [{"id": "synthetic"}]});
        (200, "application/json", models.to_string())
    } else {
        let request: Value = serde_json::from_slice(&body).unwrap();
        let prose = request["stream"] == true;
        let mut script = script.lock().unwrap();
        script.requests.push(request);
        if prose {
            let text = script
                .prose
                .pop_front()
                .unwrap_or_else(|| "Rain.".to_owned());
            drop(script);
            let mut waiting = held.0.lock().unwrap();
            while *waiting {
                waiting = held.1.wait(waiting).unwrap();
            }
            let delta = json!({"choices": [{"delta": {"content": text}}]});
            let frames = format!("data: {delta}\n\ndata: [DONE]\n\n");
            (200, "text/event-stream", frames)
        } else {
            let (status, reply) = script.plans.pop_front().unwrap_or_else(done);
            (status, "application/json", reply.to_string())
        }
    };
    // A stopped generation has closed its socket.
    let _ = write!(
        stream,
        "HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
        reply.len()
    );
}

fn read(stream: &mut TcpStream) -> Option<(String, Vec<u8>)> {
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
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, value)| value.trim().parse().ok())
            .unwrap_or(0);
        if bytes.len() >= end + 4 + length {
            return Some((head, bytes[end + 4..].to_vec()));
        }
    }
}

fn call(name: &str, arguments: &Value) -> (u16, Value) {
    let call = json!({"id": "c", "type": "function",
        "function": {"name": name, "arguments": arguments.to_string()}});
    let message = json!({"content": null, "tool_calls": [call]});
    (
        200,
        json!({
            "model": "synthetic",
            "choices": [{"message": message, "finish_reason": "tool_calls"}],
            "usage": {"prompt_tokens": 100, "completion_tokens": 10}
        }),
    )
}

pub(super) fn done() -> (u16, Value) {
    call("finish", &json!({"summary": "Planned."}))
}

/// One call that lists what a scene settles.
pub(super) fn settles(scene: &str, facts: Value) -> (u16, Value) {
    call("record_facts", &json!({"scene": scene, "facts": facts}))
}

/// An answer in the gap format, one text per gap.
pub(super) fn gaps(texts: &[&str]) -> String {
    texts
        .iter()
        .enumerate()
        .map(|(index, text)| format!("[GAP {0}]\n{text}\n[/GAP {0}]\n", index + 1))
        .collect()
}
