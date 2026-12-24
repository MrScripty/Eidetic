use super::*;
use crate::script_block_create::tests::story_project;
use eidetic_core::contracts::{ScriptBlockKind, ScriptSpanProvenance};

fn fixture() -> (Connection, Project, NodeId) {
    let (project, scene, _) = story_project();
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON; CREATE TABLE project (id INTEGER PRIMARY KEY, name TEXT NOT NULL, premise TEXT NOT NULL DEFAULT '', total_duration_ms INTEGER); INSERT INTO project VALUES (1, 'Low Tide', '', 10000);").unwrap();
    script_store::create_schema(&conn).unwrap();
    let tx = conn.transaction().unwrap();
    timeline_node_store::upsert_nodes_in_transaction(&tx, &project.timeline.nodes).unwrap();
    timeline_node_store::replace_node_arcs_in_transaction(&tx, &[]).unwrap();
    timeline_relationship_store::upsert_relationships_in_transaction(&tx, &[]).unwrap();
    tx.commit().unwrap();
    (conn, project, scene)
}

fn draft(kind: ScriptBlockKind, text: &str) -> SceneBlockDraft {
    SceneBlockDraft {
        block_id: None,
        block_kind: kind,
        text: text.into(),
    }
}

fn document_id() -> ScriptDocumentId {
    ScriptDocumentId::new(MAIN_DOCUMENT).unwrap()
}

fn blocks(conn: &Connection, node: NodeId) -> Vec<ScriptBlockProjection> {
    let id = format!("script.segment.{}", node.0);
    script_store::load_document_projection(conn, &document_id())
        .unwrap()
        .into_iter()
        .flat_map(|document| document.segments)
        .filter(|segment| segment.segment.id.as_str() == id)
        .flat_map(|segment| segment.blocks)
        .collect()
}

fn revise(
    conn: &Connection,
    node: NodeId,
    blocks_after: Vec<SceneBlockDraft>,
) -> CommandEnvelope<ReviseSceneCommand> {
    CommandEnvelope::new(ReviseSceneCommand {
        document_id: document_id(),
        source_node_id: node,
        expected_blocks: refs(&blocks(conn, node)),
        blocks: blocks_after,
    })
}

fn refs(blocks: &[ScriptBlockProjection]) -> Vec<SceneBlockRef> {
    blocks
        .iter()
        .map(|block| SceneBlockRef {
            block_id: block.block.id.clone(),
            revision_event_id: block.revision_event_id.unwrap(),
        })
        .collect()
}

fn keep(block: &ScriptBlockProjection) -> SceneBlockDraft {
    SceneBlockDraft {
        block_id: Some(block.block.id.clone()),
        block_kind: block.block.block_kind.clone(),
        text: block.block.text.clone(),
    }
}

fn texts(conn: &Connection, node: NodeId) -> Vec<String> {
    blocks(conn, node)
        .into_iter()
        .map(|block| block.block.text)
        .collect()
}

fn count(conn: &Connection, table: &str) -> u64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
        row.get(0)
    })
    .unwrap()
}

#[test]
fn writes_inserts_removes_and_replays_one_scene() {
    let (mut conn, _, scene) = fixture();
    let first = revise(
        &conn,
        scene,
        vec![
            draft(ScriptBlockKind::SceneHeading, "INT. CAFE - NIGHT"),
            draft(ScriptBlockKind::Action, "Mara waits."),
        ],
    );
    let (outcome, saved) = apply_revise_scene(&mut conn, &first, 1).unwrap();
    assert_eq!(outcome, RecordChangeOutcome::Recorded);
    assert_eq!(saved.payload.document.title, "Low Tide");
    let before = blocks(&conn, scene);

    let second = revise(
        &conn,
        scene,
        vec![
            keep(&before[0]),
            draft(ScriptBlockKind::Action, "Rain."),
            keep(&before[1]),
        ],
    );
    apply_revise_scene(&mut conn, &second, 2).unwrap();
    assert_eq!(
        texts(&conn, scene),
        ["INT. CAFE - NIGHT", "Rain.", "Mara waits."]
    );
    let after = blocks(&conn, scene);
    assert_eq!(after[0].revision_event_id, before[0].revision_event_id);
    assert_eq!(after[2].revision_event_id, before[1].revision_event_id);

    let events = count(&conn, "change_events");
    let replay = apply_revise_scene(&mut conn, &first, 3).unwrap().0;
    assert_ne!(replay, RecordChangeOutcome::Recorded);
    assert_eq!(count(&conn, "change_events"), events);
    assert_eq!(texts(&conn, scene).len(), 3);

    let clear = revise(&conn, scene, Vec::new());
    apply_revise_scene(&mut conn, &clear, 4).unwrap();
    assert!(texts(&conn, scene).is_empty());
}

#[test]
fn a_stale_save_changes_nothing() {
    let (mut conn, _, scene) = fixture();
    let one = revise(&conn, scene, vec![draft(ScriptBlockKind::Action, "One.")]);
    let two = revise(&conn, scene, vec![draft(ScriptBlockKind::Action, "Two.")]);
    apply_revise_scene(&mut conn, &one, 1).unwrap();
    let events = count(&conn, "change_events");
    let error = apply_revise_scene(&mut conn, &two, 2).unwrap_err();
    assert!(error.to_string().contains("changed since it was opened"));
    assert_eq!(texts(&conn, scene), ["One."]);
    assert_eq!(count(&conn, "change_events"), events);
}

#[test]
fn starting_a_scene_keeps_the_clip_and_moves_the_text() {
    let (mut conn, project, scene) = fixture();
    let write = revise(
        &conn,
        scene,
        vec![
            draft(ScriptBlockKind::SceneHeading, "INT. CAFE - NIGHT"),
            draft(ScriptBlockKind::Action, "Mara waits."),
            draft(ScriptBlockKind::Action, "Dawn."),
        ],
    );
    apply_revise_scene(&mut conn, &write, 1).unwrap();
    let before = blocks(&conn, scene);
    let new_scene = NodeId(uuid::Uuid::new_v4());
    let command = CommandEnvelope::new(StartSceneCommand {
        document_id: document_id(),
        source_node_id: scene,
        new_node_id: new_scene,
        new_node_name: "EXT. PIER - DAWN".into(),
        expected_blocks: refs(&before),
        blocks: vec![keep(&before[0]), keep(&before[1])],
        new_blocks: vec![
            draft(ScriptBlockKind::SceneHeading, "EXT. PIER - DAWN"),
            draft(ScriptBlockKind::Action, "Dawn."),
        ],
    });
    apply_start_scene(&mut conn, &project, &command, 2).unwrap();

    assert_eq!(texts(&conn, scene), ["INT. CAFE - NIGHT", "Mara waits."]);
    assert_eq!(texts(&conn, new_scene), ["EXT. PIER - DAWN", "Dawn."]);
    let nodes = timeline_node_store::load_nodes(&conn).unwrap();
    let find = |id| nodes.iter().find(|node| node.id == id).unwrap();
    let (kept, new) = (find(scene), find(new_scene));
    assert_eq!(kept.name, "Cafe");
    assert_eq!(kept.content.notes, "Planning context stays separate");
    assert_eq!(kept.time_range.start_ms, 1000);
    assert_eq!(kept.time_range.end_ms, new.time_range.start_ms);
    assert_eq!(new.time_range.end_ms, 2000);
    assert_eq!(new.parent_id, kept.parent_id);

    let document = script_store::load_document_projection(&conn, &document_id())
        .unwrap()
        .unwrap();
    let order: Vec<_> = document
        .segments
        .iter()
        .map(|segment| (segment.segment.start_ms, segment.segment.end_ms))
        .collect();
    assert_eq!(
        order,
        [
            (1000, kept.time_range.end_ms),
            (new.time_range.start_ms, 2000)
        ]
    );
    // The same command again changes nothing.
    let count_before = nodes.len();
    apply_start_scene(&mut conn, &project, &command, 3).unwrap();
    assert_eq!(
        timeline_node_store::load_nodes(&conn).unwrap().len(),
        count_before
    );
}

#[test]
fn a_new_scene_needs_a_heading_and_a_current_timeline() {
    let (mut conn, project, scene) = fixture();
    let command = |name: &str| {
        CommandEnvelope::new(StartSceneCommand {
            document_id: document_id(),
            source_node_id: scene,
            new_node_id: NodeId(uuid::Uuid::new_v4()),
            new_node_name: name.into(),
            expected_blocks: Vec::new(),
            blocks: Vec::new(),
            new_blocks: vec![draft(ScriptBlockKind::SceneHeading, "INT. SHED")],
        })
    };
    assert!(apply_start_scene(&mut conn, &project, &command("  "), 1).is_err());
    let mut stale = project.clone();
    stale.timeline.nodes[0].name = "Old".into();
    assert!(apply_start_scene(&mut conn, &stale, &command("Shed"), 1).is_err());
    assert_eq!(
        timeline_node_store::load_nodes(&conn).unwrap().len(),
        project.timeline.nodes.len()
    );
    assert!(blocks(&conn, scene).is_empty());
}

#[test]
fn deleting_a_clip_removes_its_screenplay_unless_it_is_locked() {
    let (mut conn, project, scene) = fixture();
    let write = revise(&conn, scene, vec![draft(ScriptBlockKind::Action, "One.")]);
    apply_revise_scene(&mut conn, &write, 1).unwrap();
    let span = blocks(&conn, scene)[0].spans[0].id.clone();
    assert_eq!(
        blocks(&conn, scene)[0].spans[0].provenance,
        ScriptSpanProvenance::UserEdited
    );
    let delete = || {
        CommandEnvelope::new(eidetic_core::contracts::DeleteTimelineNodeCommand { node_id: scene })
    };
    let lock = |conn: &Connection, deleted: Option<&str>| {
        conn.execute(
            "INSERT OR REPLACE INTO script_locks (id, span_id, reason, created_event_id, updated_event_id, deleted_event_id)
             SELECT 'lock', ?1, 'keep', updated_event_id, updated_event_id, ?2 FROM script_spans WHERE id = ?1",
            rusqlite::params![span.as_str(), deleted],
        )
        .unwrap();
    };
    lock(&conn, None);
    let run = |conn: &mut Connection| {
        crate::timeline_command::record_delete_timeline_node_history(conn, &project, &delete(), 2)
    };
    assert!(run(&mut conn).is_err());
    assert_eq!(texts(&conn, scene), ["One."]);
    conn.execute("DELETE FROM script_locks", []).unwrap();
    run(&mut conn).unwrap();
    assert!(texts(&conn, scene).is_empty());
}
