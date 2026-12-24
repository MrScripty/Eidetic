//! The tools a model sees, over one project file. Arguments are read leniently
//! and every refusal says what to send instead.
use std::collections::BTreeSet;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use eidetic_core::contracts::*;
use eidetic_core::timeline::node::NodeId;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::read::{Answer, Memory, ReadError, wrong};
use super::record::{FactOutcome, ReadClock, record_facts};
use super::render::{fact_line, statement};
use crate::history_store::HistoryStoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoryTool {
    SceneBrief,
    LookUp,
    FindInScript,
    ReadScene,
    RecordFacts,
    ScenesAffected,
}

/// What a tool is told about itself, in the OpenAI function form.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: String,
    pub parameters: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolReply {
    pub text: String,
    pub is_error: bool,
    /// Stored facts changed, so an earlier read may be out of date.
    pub changed: bool,
}

impl StoryTool {
    pub const READERS: &'static [Self] = &[
        Self::SceneBrief,
        Self::LookUp,
        Self::FindInScript,
        Self::ReadScene,
    ];
    pub const PLANNERS: &'static [Self] = &[
        Self::SceneBrief,
        Self::LookUp,
        Self::FindInScript,
        Self::ReadScene,
        Self::RecordFacts,
    ];
    pub const ALL: &'static [Self] = &[
        Self::SceneBrief,
        Self::LookUp,
        Self::FindInScript,
        Self::ReadScene,
        Self::RecordFacts,
        Self::ScenesAffected,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::SceneBrief => "scene_brief",
            Self::LookUp => "look_up",
            Self::FindInScript => "find_in_script",
            Self::ReadScene => "read_scene",
            Self::RecordFacts => "record_facts",
            Self::ScenesAffected => "scenes_affected",
        }
    }

    pub fn writes(self) -> bool {
        self == Self::RecordFacts
    }

    // serde_json keeps object keys sorted, which is also what one reported
    // parser bug needs: it drops arguments that are declared out of order.
    pub fn spec(self) -> ToolSpec {
        let scene = json!({"type": "string", "description": "Scene handle, like S12"});
        let kinds: Vec<&str> = StoryFactKind::ALL
            .iter()
            .map(|kind| kind.as_str())
            .collect();
        let closed = |properties: Value, required: Value| {
            json!({
                "type": "object", "additionalProperties": false,
                "properties": properties, "required": required
            })
        };
        let (description, parameters) = match self {
            Self::SceneBrief => (
                "Everything to know before writing a scene: when and where it is, who is in it and their state as it begins, the writer's notes and lines, and the scenes either side.",
                closed(json!({"scene": scene}), json!(["scene"])),
            ),
            Self::LookUp => (
                "What is true about one to three people, places or things as a scene begins. Facts from later scenes are listed apart.",
                closed(
                    json!({
                        "about": {
                            "type": "array", "items": {"type": "string"},
                            "minItems": 1, "maxItems": 3,
                            "description": "Names from the story bible"
                        },
                        "kind": {"type": "string", "enum": kinds, "description": "Only this kind of fact"},
                        "scene": scene
                    }),
                    json!(["about", "scene"]),
                ),
            ),
            Self::FindInScript => (
                "Lines of the script that contain some words, up to and including a scene.",
                closed(
                    json!({
                        "include_later": {"type": "boolean", "description": "Also search later scenes"},
                        "scene": scene,
                        "words": {"type": "string", "description": "Words that appear in the script"}
                    }),
                    json!(["scene", "words"]),
                ),
            ),
            Self::ReadScene => (
                "The script of one scene, with line numbers.",
                closed(
                    json!({
                        "from_line": {"type": "integer", "minimum": 1, "description": "Start here, to continue a long scene"},
                        "scene": scene
                    }),
                    json!(["scene"]),
                ),
            ),
            Self::RecordFacts => (
                "Save facts a scene sets that later scenes must respect. Not moods, postures or passing actions.",
                closed(
                    json!({
                        "facts": {
                            "type": "array", "minItems": 1, "maxItems": STORY_FACT_MAX_BATCH,
                            "items": closed(
                                json!({
                                    "about": {"type": "string", "description": "Whom or what it is about, a name from the story bible"},
                                    "holder": {"type": "string", "description": "Only for a belief, claim or intention: who has it"},
                                    "kind": {"type": "string", "enum": kinds},
                                    "negated": {"type": "boolean", "description": "True when it is no longer or not so"},
                                    "since": {"type": "string", "description": "Only when it was already so before this scene: an earlier scene like S4, or start"},
                                    "stance": {"type": "string", "enum": ["believes", "claims", "intends"], "description": "Only with holder"},
                                    "value": {"type": "string", "description": "The fact in a few words: a place, an object, what is known"},
                                    "with": {"type": "string", "description": "For kind relationship: the other person"}
                                }),
                                json!(["about", "kind", "value"]),
                            )
                        },
                        "scene": scene
                    }),
                    json!(["facts", "scene"]),
                ),
            ),
            Self::ScenesAffected => (
                "Written scenes to check because of one fact, with the old and new value in each.",
                closed(
                    json!({"fact": {"type": "string", "description": "Fact handle, like F31"}}),
                    json!(["fact"]),
                ),
            ),
        };
        ToolSpec {
            name: self.name(),
            description: description.to_owned(),
            parameters,
        }
    }

    fn example(self) -> &'static str {
        match self {
            Self::SceneBrief | Self::ReadScene => r#"{"scene": "S12"}"#,
            Self::LookUp => r#"{"about": ["Mara"], "scene": "S12"}"#,
            Self::FindInScript => r#"{"scene": "S12", "words": "brass key"}"#,
            Self::RecordFacts => {
                r#"{"facts": [{"about": "Mara", "kind": "holds", "value": "brass key"}], "scene": "S12"}"#
            }
            Self::ScenesAffected => r#"{"fact": "F31"}"#,
        }
    }
}

/// One agent's use of a project: which tools it has and what it has read.
pub struct StoryTools {
    conn: Connection,
    allowed: Vec<StoryTool>,
    run_id: String,
    calls: u32,
    clock: ReadClock,
    given: BTreeSet<u32>,
}

impl StoryTools {
    /// `run_id` marks this agent's writes. Without a writing tool the project
    /// file is opened read-only.
    pub fn open(
        path: &Path,
        allowed: &[StoryTool],
        run_id: impl Into<String>,
    ) -> Result<Self, String> {
        let writes = allowed.iter().any(|tool| tool.writes());
        if !path.is_file() {
            return Err("There is no project file at that path.".to_owned());
        }
        let conn = if writes {
            crate::sqlite::open_write_connection(path)
        } else {
            Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )
        }
        .map_err(|error| format!("The project file could not be opened: {error}"))?;
        conn.set_prepared_statement_cache_capacity(48);
        let internal = |error: HistoryStoreError| format!("The project could not be read: {error}");
        if !super::schema::exists(&conn).map_err(internal)? {
            let is_project: bool = conn
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name = 'nodes')",
                    [],
                    |row| row.get(0),
                )
                .map_err(|error| internal(error.into()))?;
            if !is_project {
                return Err("That file is not an Eidetic project.".to_owned());
            }
            if !writes {
                return Err("This project was made before story memory. Open it once in Eidetic to update it, then try again.".to_owned());
            }
            super::create_schema(&conn).map_err(internal)?;
        }
        let clock = ReadClock {
            default: ReadClock::now(&conn).map_err(internal)?,
            ..ReadClock::default()
        };
        Ok(Self {
            conn,
            allowed: allowed.to_vec(),
            run_id: run_id.into(),
            calls: 0,
            clock,
            given: BTreeSet::new(),
        })
    }

    pub fn specs(&self) -> Vec<ToolSpec> {
        self.allowed.iter().map(|tool| tool.spec()).collect()
    }

    /// Facts shown as true so far, for the receipt of a scene written from them.
    pub fn given(&self) -> Vec<u32> {
        self.given.iter().copied().collect()
    }

    pub fn call(&mut self, name: &str, arguments: &Value) -> ToolReply {
        self.calls += 1;
        match self.try_call(name, arguments) {
            Ok((text, changed)) => ToolReply {
                text,
                is_error: false,
                changed,
            },
            Err(ReadError::Caller(text)) => ToolReply {
                text,
                is_error: true,
                changed: false,
            },
            Err(ReadError::Store(error)) => {
                // Database text can hold ids and means nothing to a model.
                tracing::error!(%error, tool = name, "story tool failed");
                ToolReply {
                    text: format!(
                        "{name} could not reach the story just now; your arguments were fine. Send the same call once more, or carry on without it."
                    ),
                    is_error: true,
                    changed: false,
                }
            }
        }
    }

    fn try_call(&mut self, name: &str, arguments: &Value) -> Result<(String, bool), ReadError> {
        let Some(tool) = self
            .allowed
            .iter()
            .copied()
            .find(|tool| tool.name() == name)
        else {
            let names: Vec<&str> = self.allowed.iter().map(|tool| tool.name()).collect();
            return wrong(format!(
                "There is no tool \"{}\". Use one of: {}.",
                super::render::clip(name, 40),
                names.join(", ")
            ));
        };
        let args = Args::new(tool, arguments)?;
        if tool == StoryTool::RecordFacts {
            return self.record(&args);
        }
        let tx = self.conn.unchecked_transaction()?;
        let now = ReadClock::now(&tx)?;
        let memory = Memory::load(&tx)?;
        let answer = match tool {
            StoryTool::SceneBrief => memory.scene_brief(&args.text("scene")?)?,
            StoryTool::LookUp => {
                let about = args.names("about")?;
                let kind = args
                    .optional("kind")?
                    .map(|kind| parse_kind(&kind))
                    .transpose()?;
                memory.look_up(&about, &args.text("scene")?, kind)?
            }
            StoryTool::FindInScript => memory.find_in_script(
                &args.text("words")?,
                &args.text("scene")?,
                args.flag("include_later")?,
            )?,
            StoryTool::ReadScene => {
                memory.read_scene(&args.text("scene")?, args.number("from_line")?.unwrap_or(1))?
            }
            StoryTool::ScenesAffected => memory.scenes_affected(&args.text("fact")?)?,
            StoryTool::RecordFacts => Answer::default(),
        };
        drop(memory);
        tx.finish()?;
        for entry in answer.entries {
            self.clock.by_entry.insert(entry, now);
        }
        self.given.extend(answer.given);
        Ok((answer.text + &args.ignored(), false))
    }

    fn record(&mut self, args: &Args) -> Result<(String, bool), ReadError> {
        let given = args.list("facts")?;
        if given.is_empty() || given.len() > STORY_FACT_MAX_BATCH {
            return wrong(format!(
                "Send 1 to {STORY_FACT_MAX_BATCH} facts in one call; you sent {}.",
                given.len()
            ));
        }
        // Resolve names first, so one bad fact does not lose the good ones.
        let mut drafts = Vec::new();
        let mut results: Vec<Option<String>> = Vec::new();
        {
            let tx = self.conn.unchecked_transaction()?;
            let memory = Memory::load(&tx)?;
            let scene = args.text("scene")?;
            let scene = memory.scene(&scene)?.number;
            for fact in &given {
                match draft(&memory, scene, fact) {
                    Ok(draft) => {
                        drafts.push(draft);
                        results.push(None);
                    }
                    Err(ReadError::Caller(problem)) => {
                        results.push(Some(format!("not saved. {problem}")));
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        let mut changed = false;
        if !drafts.is_empty() {
            let count = drafts.len();
            let command = CommandEnvelope {
                id: call_id(&self.run_id, self.calls),
                payload: RecordStoryFactsCommand {
                    source: StoryFactSource::Ai,
                    facts: drafts,
                    origin: Some(StoryFactOrigin {
                        run_id: self.run_id.clone(),
                        turn: 0,
                        call: self.calls,
                    }),
                },
            };
            let (_, outcomes) =
                record_facts(&mut self.conn, &command, Some(&self.clock), now_ms())?;
            debug_assert_eq!(count, outcomes.len());
            changed = outcomes.iter().any(|outcome| {
                matches!(
                    outcome,
                    FactOutcome::Saved { .. } | FactOutcome::AskedWriter { .. }
                )
            });
            let mut outcomes = outcomes.iter().map(describe);
            for result in results.iter_mut().filter(|result| result.is_none()) {
                *result = outcomes.next();
            }
        }
        let refused = results
            .iter()
            .flatten()
            .filter(|text| text.starts_with("not saved"))
            .count();
        let mut text: String = results
            .iter()
            .flatten()
            .enumerate()
            .map(|(index, result)| format!("{}. {result}\n", index + 1))
            .collect();
        if refused == results.len() {
            return wrong(text.trim_end().to_owned());
        }
        if refused > 0 {
            text.push_str("Send only the facts that were not saved, corrected.");
        }
        Ok((text.trim_end().to_owned(), changed))
    }
}

fn describe(outcome: &FactOutcome) -> String {
    match outcome {
        FactOutcome::Saved {
            fact,
            replaces,
            later,
            beside,
        } => {
            let mut text = format!("saved. {}", fact_line(fact));
            if let Some(old) = replaces {
                text.push_str(&format!(". Takes over from {}", fact_line(old)));
            }
            if let Some(later) = later {
                text.push_str(&format!(
                    ". A later scene already settles this: {}. Don't contradict it",
                    fact_line(later)
                ));
            }
            if !beside.is_empty() {
                text.push_str(&format!(
                    ". Still true beside it: {}. If one of these has ended, record it again with negated true",
                    beside.iter().map(fact_line).collect::<Vec<_>>().join("; ")
                ));
            }
            text
        }
        FactOutcome::AlreadyKnown { fact } => {
            format!("already known, nothing to do. {}", fact_line(fact))
        }
        FactOutcome::AskedWriter { fact, against } => format!(
            "not used. It disagrees with the writer's {}. The writer will be asked about \"{}\"; until then keep to theirs",
            fact_line(against),
            statement(fact)
        ),
        FactOutcome::Refused { reason } => format!("not saved. {reason}"),
    }
}

/// Turn one fact as the model wrote it into one the store accepts.
fn draft(memory: &Memory<'_>, scene: u32, fact: &Value) -> Result<StoryFactDraft, ReadError> {
    const FIELDS: &[&str] = &[
        "about", "holder", "kind", "negated", "since", "stance", "value", "with",
    ];
    let Some(object) = fact.as_object() else {
        return wrong(
            "Each fact is an object like {\"about\": \"Mara\", \"kind\": \"holds\", \"value\": \"brass key\"}.",
        );
    };
    // A dropped detail could save the wrong fact, so extra fields are refused here.
    if let Some(extra) = object.keys().find(|key| !FIELDS.contains(&key.as_str())) {
        return wrong(format!(
            "A fact has no \"{extra}\". Its fields are {}.",
            FIELDS.join(", ")
        ));
    }
    let args = Args {
        tool: StoryTool::RecordFacts,
        given: object.clone(),
    };
    let missing = |name: &str| {
        ReadError::Caller(format!(
            "This fact has no \"{name}\". A fact looks like {{\"about\": \"Mara\", \"kind\": \"holds\", \"value\": \"brass key\"}}."
        ))
    };
    let about = args.optional("about")?.ok_or_else(|| missing("about"))?;
    let kind = parse_kind(&args.optional("kind")?.ok_or_else(|| missing("kind"))?)?;
    let with = args.optional("with")?;
    let value = args.optional("value")?;
    if kind != StoryFactKind::Relationship && with.is_some() && value.is_some() {
        return wrong(
            "\"with\" is only for kind relationship. Put the whole fact in \"value\" and leave \"with\" out.",
        );
    }
    let (value, with) = match kind {
        StoryFactKind::Relationship => (value, with),
        _ => (value.or(with), None),
    };
    let value = value.ok_or_else(|| missing("value"))?;
    if value.chars().count() > STORY_FACT_MAX_CHARS {
        return wrong(format!(
            "The value is {} characters; keep it under {STORY_FACT_MAX_CHARS} and split separate facts.",
            value.chars().count()
        ));
    }

    let subject = memory.entry(&about, false)?;
    let id = |entry: &super::names::Entry| {
        BibleGraphNodeId::new(&entry.id)
            .map_err(|error| ReadError::Store(HistoryStoreError::InvalidId(error.to_string())))
    };
    let mut draft = StoryFactDraft::new(id(subject)?, kind, value.clone());
    match kind {
        StoryFactKind::Relationship => {
            let Some(with) = with else {
                return wrong("Kind relationship needs \"with\": the name of the other person.");
            };
            draft.object = Some(id(memory.entry(&with, false)?)?);
        }
        // A place or object in the bible is linked, so it is found from both sides.
        StoryFactKind::Location | StoryFactKind::Holds => {
            use super::names::Lookup;
            match memory.cast.find(&value, false) {
                Lookup::Found(entry) if entry.id != subject.id => {
                    draft.object = Some(id(entry)?);
                    draft.value = None;
                }
                Lookup::Found(_) => {
                    return wrong(format!(
                        "\"{}\" cannot be its own {}. Put the place or object in \"value\".",
                        subject.name,
                        kind.as_str()
                    ));
                }
                Lookup::Several(entries) => {
                    return wrong(format!(
                        "\"{value}\" could be {}. Send the full name.",
                        super::read::name_list(&entries)
                    ));
                }
                Lookup::Missing(_) => {}
            }
        }
        _ => {}
    }
    draft.negated = args.flag("negated")?;
    let stance = args.optional("stance")?;
    draft.holder = args
        .optional("holder")?
        .map(|holder| memory.entry(&holder, false).and_then(id))
        .transpose()?;
    draft.stance = match (stance, draft.holder.is_some()) {
        (None, false) => None,
        (Some(stance), true) => match StoryFactStance::parse(&stance.to_lowercase()) {
            Some(stance) => Some(stance),
            None => return wrong("\"stance\" is one of believes, claims, intends."),
        },
        (None, true) => {
            return wrong("\"holder\" needs \"stance\" too: believes, claims or intends.");
        }
        (Some(_), false) => {
            return wrong("\"stance\" needs \"holder\" too: the name of who thinks it.");
        }
    };
    let node = |scene: u32| -> Result<NodeId, ReadError> {
        memory
            .order
            .get(scene)
            .and_then(|scene| Uuid::parse_str(&scene.node_id).ok())
            .map(NodeId)
            .ok_or_else(|| {
                ReadError::Store(HistoryStoreError::InvalidValue(format!(
                    "S{scene} has no usable node"
                )))
            })
    };
    draft.stated_scene = Some(node(scene)?);
    draft.from_scene = match args.optional("since")? {
        None => Some(node(scene)?),
        Some(since) if matches!(since.to_lowercase().as_str(), "start" | "the start") => None,
        Some(since) => {
            let since = memory.scene(&since)?;
            if memory.order.rank(since.number) > memory.order.rank(scene) {
                return wrong(format!(
                    "\"since\" is {}, which happens after S{scene}. Send an earlier scene, start, or leave it out.",
                    since.label()
                ));
            }
            Some(node(since.number)?)
        }
    };
    Ok(draft)
}

fn parse_kind(kind: &str) -> Result<StoryFactKind, ReadError> {
    match StoryFactKind::parse(kind.trim().to_lowercase().as_str()) {
        Some(kind) => Ok(kind),
        None => wrong(format!(
            "\"{}\" is not a kind of fact. Use one of: {}.",
            super::render::clip(kind, 40),
            StoryFactKind::ALL
                .iter()
                .map(|kind| kind.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// The same call in the same run is the same command, so it is saved once.
fn call_id(run_id: &str, call: u32) -> CommandId {
    let run = Uuid::parse_str(run_id).unwrap_or_else(|_| Uuid::new_v4());
    CommandId(crate::command_service_support::derived_command_uuid(
        CommandId(run),
        format!("call-{call:08}").as_bytes(),
    ))
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

/// Arguments as a model really sends them: numbers for handles, one name where
/// a list belongs, "true" in quotes, or a whole object in a string.
struct Args {
    tool: StoryTool,
    given: Map<String, Value>,
}

impl Args {
    fn new(tool: StoryTool, given: &Value) -> Result<Self, ReadError> {
        let unpacked = match given {
            Value::String(text) => serde_json::from_str(text).unwrap_or(Value::Null),
            other => other.clone(),
        };
        let args = Self {
            tool,
            given: match unpacked {
                Value::Object(given) => given,
                Value::Null => Map::new(),
                _ => {
                    return wrong(format!(
                        "{} takes one JSON object, like {}.",
                        tool.name(),
                        tool.example()
                    ));
                }
            },
        };
        let spec = tool.spec();
        let missing: Vec<String> = spec.parameters["required"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|name| args.value(name).is_none())
            .map(|name| format!("\"{name}\""))
            .collect();
        if missing.is_empty() {
            return Ok(args);
        }
        let unknown = args.unknown();
        let extra = if unknown.is_empty() {
            String::new()
        } else {
            format!(" It does not take \"{}\".", unknown.join("\", \""))
        };
        wrong(format!(
            "{} needs {}.{extra} Send it like {}.",
            tool.name(),
            missing.join(" and "),
            tool.example()
        ))
    }

    fn value(&self, name: &str) -> Option<&Value> {
        self.given.get(name).filter(|value| match value {
            Value::Null => false,
            Value::String(text) => !text.trim().is_empty(),
            _ => true,
        })
    }

    fn unknown(&self) -> Vec<String> {
        let spec = self.tool.spec();
        self.given
            .keys()
            .filter(|key| spec.parameters["properties"].get(key.as_str()).is_none())
            .cloned()
            .collect()
    }

    fn ignored(&self) -> String {
        match self.unknown().as_slice() {
            [] => String::new(),
            names => format!(
                "\n({} takes no \"{}\"; ignored.)",
                self.tool.name(),
                names.join("\", \"")
            ),
        }
    }

    fn optional(&self, name: &str) -> Result<Option<String>, ReadError> {
        match self.value(name) {
            None => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.trim().to_owned())),
            Some(Value::Number(number)) => Ok(Some(number.to_string())),
            Some(Value::Array(items)) if items.len() == 1 && items[0].is_string() => {
                Ok(items[0].as_str().map(|text| text.trim().to_owned()))
            }
            Some(_) => wrong(format!("Send \"{name}\" as plain text.")),
        }
    }

    fn text(&self, name: &str) -> Result<String, ReadError> {
        Ok(self.optional(name)?.unwrap_or_default())
    }

    fn list(&self, name: &str) -> Result<Vec<Value>, ReadError> {
        Ok(match self.value(name) {
            Some(Value::Array(items)) => items.clone(),
            Some(Value::String(text)) => match serde_json::from_str(text) {
                Ok(Value::Array(items)) => items,
                Ok(item @ Value::Object(_)) => vec![item],
                _ => vec![Value::String(text.clone())],
            },
            Some(item) => vec![item.clone()],
            None => Vec::new(),
        })
    }

    fn names(&self, name: &str) -> Result<Vec<String>, ReadError> {
        let names: Vec<String> = self
            .list(name)?
            .iter()
            .filter_map(Value::as_str)
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty())
            .collect();
        if names.is_empty() || names.len() > 3 {
            return wrong(format!(
                "Send \"{name}\" as one to three names, like {}.",
                self.tool.example()
            ));
        }
        Ok(names)
    }

    fn flag(&self, name: &str) -> Result<bool, ReadError> {
        match self.value(name) {
            None => Ok(false),
            Some(Value::Bool(flag)) => Ok(*flag),
            Some(Value::String(text)) if text.eq_ignore_ascii_case("true") => Ok(true),
            Some(Value::String(text)) if text.eq_ignore_ascii_case("false") => Ok(false),
            Some(_) => wrong(format!("Send \"{name}\" as true or false.")),
        }
    }

    fn number(&self, name: &str) -> Result<Option<usize>, ReadError> {
        match self.optional(name)? {
            None => Ok(None),
            Some(text) => match text.parse() {
                Ok(number) => Ok(Some(number)),
                Err(_) => wrong(format!("Send \"{name}\" as a whole number, like 40.")),
            },
        }
    }
}
