//! A saved project with numbered scenes, a small bible and a scripted model.
use std::path::PathBuf;

use eidetic_core::Template;
use eidetic_core::contracts::*;
use eidetic_core::timeline::node::{NodeId, StoryLevel, StoryNode};
use eidetic_core::timeline::timing::TimeRange;
use uuid::Uuid;

use crate::ai_generation_service::{AiGenerateRequest, start_generation};
use crate::command_service;
use crate::fill_gaps::{FillRequest, FillRun, FillRunState, start_fill};
use crate::state::{AppState, ServerEvent};
use crate::story_memory::Fact;

pub(super) const SCENE_MS: u64 = 60_000;

pub(super) struct World {
    pub state: AppState,
    pub path: PathBuf,
    /// In screen order, so `scenes[0]` is `S1`.
    pub scenes: Vec<NodeId>,
    pub sequences: Vec<NodeId>,
    events: Option<tokio::sync::broadcast::Receiver<ServerEvent>>,
}

impl Drop for World {
    fn drop(&mut self) {
        self.state.shutdown_tasks();
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", self.path.display()));
        }
    }
}

pub(super) fn entry(id: &str) -> BibleGraphNodeId {
    BibleGraphNodeId::new(id).unwrap()
}

impl World {
    /// One act, a sequence for every five scenes, and `notes` for each scene.
    pub async fn new(notes: &[String]) -> Self {
        let mut project = Template::MultiCam.build_project("Harbour");
        project.timeline.nodes.clear();
        project.timeline.node_arcs.clear();
        let total = SCENE_MS * notes.len().max(1) as u64;
        project.timeline.total_duration_ms = total;
        let range = |start: u64, end: u64| TimeRange::new(start, end).unwrap();
        let mut act = StoryNode::new("Act One", StoryLevel::Act, range(0, total));
        act.content.notes = "Mara comes home to settle an old debt.".into();
        let act_id = act.id;
        project.timeline.nodes.push(act);
        let (mut scenes, mut sequences) = (Vec::new(), Vec::new());
        for (index, notes) in notes.iter().enumerate() {
            let start = SCENE_MS * index as u64;
            if index % 5 == 0 {
                let mut sequence = StoryNode::new(
                    format!("Sequence {}", index / 5 + 1),
                    StoryLevel::Sequence,
                    range(start, total.min(start + 5 * SCENE_MS)),
                );
                sequence.parent_id = Some(act_id);
                sequence.sort_order = index as u32;
                sequence.content.notes = format!("What part {} is about.", index / 5 + 1);
                sequences.push(sequence.id);
                project.timeline.nodes.push(sequence);
            }
            let mut scene = StoryNode::new(
                format!("Scene {}", index + 1),
                StoryLevel::Scene,
                range(start, start + SCENE_MS),
            );
            scene.parent_id = sequences.last().copied();
            scene.sort_order = index as u32;
            scene.content.notes = notes.clone();
            scenes.push(scene.id);
            project.timeline.nodes.push(scene);
        }
        let path = std::env::temp_dir().join(format!("eidetic-scene-{}.db", Uuid::new_v4()));
        crate::persistence::save_project(&project, &path, None)
            .await
            .unwrap();
        let state = AppState::new().await;
        crate::project_service::replace_active_project(&state, project, path.clone());
        Self {
            state,
            path,
            scenes,
            sequences,
            events: None,
        }
    }

    pub async fn add_entry(&self, id: &str, schema: &str, name: &str) {
        command_service::create_bible_graph_node(
            &self.state,
            serde_json::from_value(serde_json::json!({"id": Uuid::new_v4(), "payload": {
                "node_id": id, "schema_key": schema, "name": name, "sort_order": 0
            }}))
            .unwrap(),
        )
        .await
        .unwrap();
    }

    pub async fn field(&self, id: &str, key: &str, value: &str) {
        command_service::set_bible_graph_field(
            &self.state,
            CommandEnvelope::new(SetBibleGraphFieldCommand {
                node_id: entry(id),
                part_id: BibleGraphPartId::new(format!("{id}.profile")).unwrap(),
                part_key: BibleGraphPartKey::new("profile").unwrap(),
                part_name: "Profile".into(),
                part_sort_order: 0,
                field_id: BibleGraphFieldId::new(format!("{id}.{key}")).unwrap(),
                field_key: BibleGraphFieldKey::new(key).unwrap(),
                value: Some(FieldValue::Text(value.into())),
                field_sort_order: 0,
            }),
        )
        .await
        .unwrap();
    }

    /// Add one of the writer's own lines to a scene.
    pub async fn line(&self, scene: usize, kind: ScriptBlockKind, text: &str) {
        let start = SCENE_MS * (scene as u64 - 1);
        command_service::create_script_block(
            &self.state,
            CommandEnvelope::new(CreateScriptBlockCommand {
                document_id: ScriptDocumentId::new("script.document.main").unwrap(),
                source_node_id: self.scenes[scene - 1],
                expected_start_ms: start,
                expected_end_ms: start + SCENE_MS,
                block_kind: kind,
                text: text.into(),
            }),
        )
        .await
        .unwrap();
    }

    /// Add a beat to a scene. It is addressed like one, by the number returned.
    pub fn add_beat(&mut self, scene: usize, order: u32, notes: &str) -> usize {
        let start = SCENE_MS * (scene as u64 - 1) + SCENE_MS / 2 * u64::from(order);
        let mut beat = StoryNode::new_child(
            format!("Beat {}", order + 1),
            StoryLevel::Beat,
            TimeRange::new(start, start + SCENE_MS / 2).unwrap(),
            self.scenes[scene - 1],
        );
        beat.sort_order = order;
        beat.content.notes = notes.into();
        self.scenes.push(beat.id);
        let mut conn = crate::sqlite::open_write_connection(&self.path).unwrap();
        let tx = conn.transaction().unwrap();
        crate::timeline_node_store::upsert_nodes_in_transaction(&tx, &[beat]).unwrap();
        tx.commit().unwrap();
        self.scenes.len()
    }

    /// Generate one scene and wait for its end.
    pub async fn generate(&mut self, scene: usize) -> Result<Vec<ServerEvent>, String> {
        self.start(scene).await?;
        self.finished(1).await
    }

    pub async fn start(&mut self, scene: usize) -> Result<(), String> {
        self.events = Some(self.state.events_tx.subscribe());
        start_generation(
            &self.state,
            AiGenerateRequest {
                node_id: self.scenes[scene - 1].0,
                story_time_ms: None,
            },
        )
        .await
        .map(|_| ())
        .map_err(|error| error.message().to_owned())
    }

    pub async fn fill(&mut self, request: FillRequest) -> Result<FillRun, String> {
        self.events = Some(self.state.events_tx.subscribe());
        start_fill(&self.state, request)
            .await
            .map_err(|error| error.message().to_owned())
    }

    /// The run once it is over.
    pub async fn filled(&mut self) -> FillRun {
        tokio::time::timeout(std::time::Duration::from_secs(60), async {
            loop {
                match crate::fill_gaps::fill_status(&self.state) {
                    Some(run) if run.state != FillRunState::Running => return run,
                    _ => tokio::time::sleep(std::time::Duration::from_millis(5)).await,
                }
            }
        })
        .await
        .expect("the run ends")
    }

    /// Everything sent until `count` generations have ended; the first failure
    /// is returned instead.
    pub async fn finished(&mut self, count: usize) -> Result<Vec<ServerEvent>, String> {
        let events = self.events.as_mut().unwrap();
        let mut seen = Vec::new();
        let mut ended = Vec::new();
        let mut failure = None;
        while ended.len() < count {
            let event = tokio::time::timeout(std::time::Duration::from_secs(60), events.recv())
                .await
                .expect("a generation ends")
                .unwrap();
            match &event {
                ServerEvent::GenerationComplete { node_id } => ended.push(*node_id),
                ServerEvent::GenerationError { node_id, error, .. } => {
                    ended.push(*node_id);
                    failure.get_or_insert(error.clone());
                }
                _ => {}
            }
            seen.push(event);
        }
        while !self.state.generating.lock().is_empty() && ended.len() == 1 {
            tokio::task::yield_now().await;
        }
        failure.map_or(Ok(seen), Err)
    }

    pub fn sql<T: rusqlite::types::FromSql>(&self, query: &str) -> T {
        crate::sqlite::open_write_connection(&self.path)
            .unwrap()
            .query_row(query, [], |row| row.get(0))
            .unwrap()
    }

    pub async fn record(&self, source: StoryFactSource, fact: StoryFactDraft) -> Fact {
        let outcome = crate::story_memory::service::record_facts(
            &self.state,
            CommandEnvelope::new(RecordStoryFactsCommand {
                source,
                facts: vec![fact],
                origin: None,
            }),
        )
        .await
        .unwrap()
        .remove(0);
        match outcome {
            crate::story_memory::FactOutcome::Saved { fact, .. } => *fact,
            other => panic!("not saved: {other:?}"),
        }
    }

    /// A fact starting in a scene, counted from one; zero is the story's start.
    pub fn fact(
        &self,
        about: &str,
        kind: StoryFactKind,
        value: &str,
        from: usize,
    ) -> StoryFactDraft {
        let mut fact = StoryFactDraft::new(entry(about), kind, value);
        fact.from_scene = from.checked_sub(1).map(|scene| self.scenes[scene]);
        fact.stated_scene = fact.from_scene;
        fact
    }

    /// Every fact as `status source statement`, by number.
    pub fn facts(&self) -> Vec<String> {
        let conn = crate::sqlite::open_write_connection(&self.path).unwrap();
        crate::story_memory::create_schema(&conn).unwrap();
        crate::story_memory::all_facts(&conn)
            .iter()
            .map(|fact| {
                format!(
                    "{} {} {}",
                    fact.status.as_str(),
                    fact.source.as_str(),
                    crate::story_memory::statement(fact)
                )
            })
            .collect()
    }

    pub async fn questions(&self) -> Vec<Fact> {
        crate::story_memory::service::attention(&self.state)
            .await
            .unwrap()
            .questions
            .into_iter()
            .map(|(fact, _)| fact)
            .collect()
    }

    pub async fn answer(&self, question: &Fact, accept: bool) {
        crate::story_memory::service::answer_question(
            &self.state,
            CommandEnvelope::new(AnswerStoryQuestionCommand {
                fact: question.number,
                expected_event_id: question.event_id,
                accept,
                expected_against_event_id: None,
            }),
        )
        .await
        .unwrap();
    }

    /// A scene's saved blocks in order.
    pub fn blocks(&self, scene: usize) -> Vec<ScriptBlockProjection> {
        let conn = crate::sqlite::open_write_connection(&self.path).unwrap();
        crate::script_store::create_schema(&conn).unwrap();
        let segment = crate::script_scene_layout::segment_id(self.scenes[scene - 1]);
        crate::script_store::load_blocks(&conn, &segment).unwrap()
    }

    /// Replace a scene's only block with the writer's words, as the page does.
    pub async fn rewrite(&self, scene: usize, text: &str) {
        let block = self.blocks(scene).remove(0);
        crate::script_scene_service::revise_scene(
            &self.state,
            CommandEnvelope::new(ReviseSceneCommand {
                document_id: ScriptDocumentId::new("script.document.main").unwrap(),
                source_node_id: self.scenes[scene - 1],
                expected_blocks: vec![SceneBlockRef {
                    block_id: block.block.id.clone(),
                    revision_event_id: block.revision_event_id.unwrap(),
                }],
                blocks: vec![SceneBlockDraft {
                    block_id: Some(block.block.id),
                    block_kind: block.block.block_kind,
                    text: text.into(),
                }],
            }),
        )
        .await
        .unwrap();
    }

    /// The scenes that may no longer fit, counted from one.
    pub fn changed_scenes(&self) -> Vec<usize> {
        let conn = crate::sqlite::open_write_connection(&self.path).unwrap();
        (1..=self.scenes.len())
            .filter(|scene| {
                let segment = crate::script_scene_layout::segment_id(self.scenes[scene - 1]);
                crate::script_impact_projection::load_impact(&conn, &segment)
                    .unwrap()
                    .is_some_and(|impact| impact.needs_review)
            })
            .collect()
    }

    pub fn text(&self, scene: usize) -> String {
        self.blocks(scene)
            .iter()
            .map(|block| block.block.text.clone())
            .collect::<Vec<_>>()
            .join("\n")
    }
}
