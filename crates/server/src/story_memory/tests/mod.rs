mod brief;
mod contradictions;
mod mcp;
mod migration;
mod reads;
mod scale;
mod service;
mod tools;
mod writes;

use eidetic_core::contracts::*;
use eidetic_core::timeline::node::NodeId;
use rusqlite::{Connection, params};
use uuid::Uuid;

use super::facts::{Fact, Select, current, later};
use super::order::StoryOrder;
use super::read::Memory;
use super::record::{self, FactOutcome};
use super::scenes;
use crate::history_store::{HistoryStoreError, RecordChangeOutcome};

pub(crate) struct TempDir(pub std::path::PathBuf);

impl TempDir {
    pub fn new() -> Self {
        let path = std::env::temp_dir().join(format!("eidetic-story-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A project file with numbered scenes, a small bible and a script.
pub(crate) struct Story {
    pub conn: Connection,
    pub path: std::path::PathBuf,
    event: String,
    _dir: TempDir,
}

pub(crate) fn node(index: u32) -> NodeId {
    NodeId(Uuid::from_u128(0x5ce_0000 + u128::from(index)))
}

pub(crate) fn entry(id: &str) -> BibleGraphNodeId {
    BibleGraphNodeId::new(id).unwrap()
}

impl Story {
    /// Scenes `S1..=count` in screen order, called "Scene 1" and so on.
    pub fn new(count: u32) -> Self {
        let dir = TempDir::new();
        let path = dir.0.join("story.db");
        let conn = crate::sqlite::open_write_connection(&path).unwrap();
        super::create_schema(&conn).unwrap();
        let event = Uuid::new_v4().to_string();
        let command = Uuid::new_v4().to_string();
        conn.execute(
            "INSERT INTO commands (id, payload_type, payload_json, created_at_ms) VALUES (?1, 'test', '{}', 1)",
            [&command],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO change_events (id, command_id, kind, summary, created_at_ms)
             VALUES (?1, ?2, 'user_edit', 'fixture', 1)",
            [&event, &command],
        )
        .unwrap();
        let story = Self {
            conn,
            path,
            event,
            _dir: dir,
        };
        for index in 1..=count {
            story.add_scene(index, &format!("Scene {index}"));
        }
        for (id, schema, name) in [
            ("mara", "character", "Mara Voss"),
            ("teo", "character", "Teo Lind"),
            ("key", "prop", "brass key"),
            ("pier", "location", "Old Pier"),
            ("cellar", "location", "Cellar"),
        ] {
            story.add_entry(id, schema, name);
        }
        story
    }

    pub fn add_scene(&self, index: u32, title: &str) {
        self.conn
            .execute(
                "INSERT INTO nodes (id, level, sort_order, start_ms, end_ms, name, content_json)
                 VALUES (?1, 'Scene', ?2, ?3, ?4, ?5, ?6)",
                params![
                    node(index).0.to_string(),
                    index,
                    index * 1000,
                    index * 1000 + 1000,
                    title,
                    serde_json::to_string(&eidetic_core::timeline::node::NodeContent::default())
                        .unwrap()
                ],
            )
            .unwrap();
    }

    pub fn notes(&self, scene: u32, notes: &str) {
        let content = eidetic_core::timeline::node::NodeContent {
            notes: notes.into(),
            ..Default::default()
        };
        self.conn
            .execute(
                "UPDATE nodes SET content_json = ?2 WHERE id = ?1",
                params![
                    node(scene).0.to_string(),
                    serde_json::to_string(&content).unwrap()
                ],
            )
            .unwrap();
    }

    pub fn delete_scene(&self, index: u32) {
        self.conn
            .execute(
                "DELETE FROM nodes WHERE id = ?1",
                [node(index).0.to_string()],
            )
            .unwrap();
    }

    /// Give a scene a new place on screen.
    pub fn move_scene(&self, index: u32, start_ms: u32) {
        self.conn
            .execute(
                "UPDATE nodes SET start_ms = ?2, end_ms = ?2 + 1 WHERE id = ?1",
                params![node(index).0.to_string(), start_ms],
            )
            .unwrap();
    }

    pub fn add_entry(&self, id: &str, schema: &str, name: &str) {
        self.conn
            .execute(
                "INSERT INTO bible_graph_nodes (id, schema_key, name, system_owned, sort_order, created_event_id)
                 VALUES (?1, ?2, ?3, 0, 0, ?4)",
                params![id, schema, name, self.event],
            )
            .unwrap();
    }

    pub fn delete_entry(&self, id: &str) {
        self.conn
            .execute(
                "UPDATE bible_graph_nodes SET deleted_event_id = ?2 WHERE id = ?1",
                params![id, self.event],
            )
            .unwrap();
    }

    pub fn field(&self, entry: &str, key: &str, value: &str) {
        let part = format!("{entry}.part");
        self.conn
            .execute(
                "INSERT OR IGNORE INTO bible_graph_parts
                 (id, node_id, part_key, name, system_owned, sort_order, created_event_id)
                 VALUES (?1, ?2, 'profile', 'Profile', 0, 0, ?3)",
                params![part, entry, self.event],
            )
            .unwrap();
        self.conn
            .execute(
                "INSERT INTO bible_graph_fields
                 (id, part_id, field_key, value_type, text_value, sort_order, updated_event_id)
                 VALUES (?1, ?2, ?3, 'text', ?4, 0, ?5)",
                params![format!("{entry}.{key}"), part, key, value, self.event],
            )
            .unwrap();
    }

    /// Add script lines to a scene as `(kind, text, by the writer)`.
    pub fn script(&self, scene: u32, lines: &[(&str, &str, bool)]) {
        let segment = format!("segment.{scene}");
        self.conn
            .execute(
                "INSERT OR IGNORE INTO script_documents
                 (id, title, sort_order, created_event_id, updated_event_id)
                 VALUES ('script.document.main', 'Script', 0, ?1, ?1)",
                [&self.event],
            )
            .unwrap();
        self.conn
            .execute(
                "INSERT INTO script_segments
                 (id, document_id, source_node_id, start_ms, end_ms, status, sort_order, created_event_id, updated_event_id)
                 VALUES (?1, 'script.document.main', ?2, ?3, ?3, 'current', ?3, ?4, ?4)",
                params![segment, node(scene).0.to_string(), scene, self.event],
            )
            .unwrap();
        for (index, (kind, text, by_writer)) in lines.iter().enumerate() {
            let block = format!("block.{scene}.{index}");
            self.conn
                .execute(
                    "INSERT INTO script_blocks (id, segment_id, block_kind, text, sort_order, updated_event_id)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![block, segment, kind, text, index as i64, self.event],
                )
                .unwrap();
            self.conn
                .execute(
                    "INSERT INTO script_spans (id, block_id, start_byte, end_byte, provenance, updated_event_id)
                     VALUES (?1, ?2, 0, ?3, ?4, ?5)",
                    params![
                        format!("span.{scene}.{index}"),
                        block,
                        text.len() as i64,
                        if *by_writer { "user_edited" } else { "ai_generated" },
                        self.event
                    ],
                )
                .unwrap();
        }
    }

    pub fn record(&mut self, source: StoryFactSource, draft: StoryFactDraft) -> FactOutcome {
        let command = CommandEnvelope::new(RecordStoryFactsCommand {
            source,
            facts: vec![draft],
            origin: None,
        });
        record::record_facts(&mut self.conn, &command, None, 1)
            .unwrap()
            .1
            .remove(0)
    }

    /// Record and expect it to be saved as true; returns its number.
    pub fn set(&mut self, source: StoryFactSource, draft: StoryFactDraft) -> u32 {
        match self.record(source, draft) {
            FactOutcome::Saved { fact, .. } => fact.number,
            other => panic!("not saved: {other:?}"),
        }
    }

    pub fn place(
        &mut self,
        scene: u32,
        placement: Option<StoryPlacement>,
    ) -> Result<RecordChangeOutcome, HistoryStoreError> {
        let expected_event_id = StoryOrder::load(&self.conn)
            .unwrap()
            .by_node(&node(scene).0.to_string())
            .and_then(|scene| scene.placed_event_id.clone())
            .map(|id| ChangeEventId(Uuid::parse_str(&id).unwrap()));
        let command = CommandEnvelope::new(SetStoryPlacementCommand {
            scene: node(scene),
            placement,
            expected_event_id,
        });
        scenes::set_placement(&mut self.conn, &command, 1)
    }

    fn rank(&self, scene: u32) -> (StoryOrder, usize) {
        let order = StoryOrder::load(&self.conn).unwrap();
        let rank = order.rank(scene).unwrap();
        (order, rank)
    }

    pub fn facts_at(&self, scene: u32, about: &str) -> Vec<Fact> {
        let (order, at) = self.rank(scene);
        current(&self.conn, &order, at, &Select::About(&[about.into()])).unwrap()
    }

    /// Statements true as a scene begins, sorted.
    pub fn true_at(&self, scene: u32, about: &str) -> Vec<String> {
        let mut statements: Vec<String> = self
            .facts_at(scene, about)
            .iter()
            .map(super::render::statement)
            .collect();
        statements.sort();
        statements
    }

    pub fn later_than(&self, scene: u32, about: &str) -> Vec<u32> {
        let (order, at) = self.rank(scene);
        later(&self.conn, &order, at, &Select::About(&[about.into()]))
            .unwrap()
            .iter()
            .map(|fact| fact.number)
            .collect()
    }

    pub fn by_number(&self, number: u32) -> Fact {
        super::facts::by_number(&self.conn, number)
            .unwrap()
            .unwrap()
    }

    pub fn memory<T>(&self, work: impl FnOnce(&Memory<'_>) -> T) -> T {
        work(&Memory::load(&self.conn).unwrap())
    }

    pub fn events(&self) -> i64 {
        self.conn
            .query_row("SELECT count(*) FROM change_events", [], |row| row.get(0))
            .unwrap()
    }
}

/// A fact starting in a scene; zero means from the start of the story.
pub(crate) fn draft(
    subject: &str,
    kind: StoryFactKind,
    value: &str,
    from_scene: u32,
) -> StoryFactDraft {
    let mut draft = StoryFactDraft::new(entry(subject), kind, value);
    draft.from_scene = (from_scene > 0).then(|| node(from_scene));
    draft.stated_scene = draft.from_scene;
    draft
}

pub(crate) fn holds(subject: &str, object: &str, from_scene: u32) -> StoryFactDraft {
    let mut draft = draft(subject, StoryFactKind::Holds, "", from_scene);
    draft.value = None;
    draft.object = Some(entry(object));
    draft
}

pub(crate) use eidetic_core::contracts::StoryFactKind as Kind;
pub(crate) use eidetic_core::contracts::StoryFactSource::{Ai, Writer};
