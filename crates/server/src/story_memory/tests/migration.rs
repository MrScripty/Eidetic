use super::*;

/// The timeline, bible and script tables as they were before story memory.
#[test]
fn an_older_project_gets_numbered_scenes_and_a_searchable_script() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON").unwrap();
    crate::bible_graph_store::create_schema(&conn).unwrap();
    crate::script_store::create_schema(&conn).unwrap();
    crate::timeline_node_store::create_schema(&conn).unwrap();
    conn.execute_batch(
        "INSERT INTO commands (id, payload_type, payload_json, created_at_ms) VALUES ('c', 'old', '{}', 1);
         INSERT INTO change_events (id, command_id, kind, summary, created_at_ms) VALUES ('e', 'c', 'user_edit', '', 1);
         INSERT INTO nodes (id, level, sort_order, start_ms, end_ms, name) VALUES
            ('late', 'Scene', 0, 500, 900, 'Second'), ('act', 'Act', 0, 0, 900, 'Act'),
            ('early', 'Scene', 1, 0, 500, 'First');
         INSERT INTO script_documents VALUES ('script.document.main', 'Script', 0, 'e', 'e', NULL);
         INSERT INTO script_segments VALUES ('g', 'script.document.main', 'late', 500, 900, 'current', 0, 'e', 'e', NULL);
         INSERT INTO script_blocks VALUES ('b', 'g', 'action', 'The lantern gutters.', 0, 'e', NULL);",
    )
    .unwrap();
    super::super::create_schema(&conn).unwrap();
    super::super::create_schema(&conn).unwrap();
    let numbers = |conn: &Connection| -> Vec<(u32, String)> {
        conn.prepare("SELECT number, node_id FROM story_scenes ORDER BY number")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let expected = vec![(1, "early".to_owned()), (2, "late".to_owned())];
    assert_eq!(numbers(&conn), expected);
    let find = |conn: &Connection, words: &str| {
        Memory::load(conn)
            .unwrap()
            .find_in_script(words, "S2", false)
            .unwrap()
            .text
    };
    assert_eq!(
        find(&conn, "lanterns"),
        "S2 Second line 1: The lantern gutters."
    );

    // The broad save deletes and re-inserts every node; handles must not move.
    let tx = conn.transaction().unwrap();
    tx.execute_batch(
        "CREATE TEMP TABLE kept AS SELECT * FROM nodes; DELETE FROM nodes;
         INSERT INTO nodes SELECT * FROM kept ORDER BY id DESC;
         INSERT INTO nodes (id, level, start_ms, end_ms, name) VALUES ('new', 'Scene', 100, 200, 'New');",
    )
    .unwrap();
    tx.commit().unwrap();
    assert_eq!(numbers(&conn)[..2], expected[..]);
    assert_eq!(numbers(&conn).len(), 3);

    conn.execute("UPDATE script_blocks SET text = 'The candle gutters.'", [])
        .unwrap();
    assert!(find(&conn, "lantern").starts_with("No line has"));
    assert!(find(&conn, "candle").starts_with("S2 Second line 1"));
}

/// A whole project saved without story memory opens and saves as before.
#[tokio::test]
async fn a_project_saved_before_story_memory_opens_and_is_updated_by_its_next_save() {
    let dir = TempDir::new();
    let path = dir.0.join("old.db");
    let mut project = eidetic_core::Template::MultiCam.build_project("Old");
    let scene = eidetic_core::timeline::node::StoryNode::new(
        "Opening",
        eidetic_core::timeline::node::StoryLevel::Scene,
        eidetic_core::timeline::timing::TimeRange::new(0, 1_000).unwrap(),
    );
    let scene_id = scene.id.0.to_string();
    project.timeline.nodes.push(scene);
    crate::persistence::save_project(&project, &path, None)
        .await
        .unwrap();
    // Take the file back to what an older build wrote.
    let conn = crate::sqlite::open_write_connection(&path).unwrap();
    conn.execute_batch(
        "DROP TRIGGER story_scene_number_on_insert; DROP TRIGGER story_scene_number_on_level;
         DROP TRIGGER story_script_on_insert; DROP TRIGGER story_script_on_text;
         DROP TRIGGER story_script_on_delete; DROP TABLE story_scene_receipts;
         DROP TABLE story_fact_statements; DROP TABLE story_facts; DROP TABLE story_scenes; DROP TABLE story_script_fts;
         DROP TABLE story_script_rows;",
    )
    .unwrap();
    // It may also hold runs and proposals from the first agent design.
    conn.execute_batch(
        r#"INSERT INTO commands VALUES ('00000000-0000-4000-8000-000000000002', 'agent_workflow.record_run', '{}', 1);
         INSERT INTO change_events VALUES
            ('00000000-0000-4000-8000-000000000001', '00000000-0000-4000-8000-000000000002', 'agent_workflow', 'old run', 1);
         CREATE TABLE agent_runs (id TEXT PRIMARY KEY, workflow_id TEXT NOT NULL);
         CREATE TABLE graph_proposals (id TEXT PRIMARY KEY, target_json TEXT NOT NULL);
         INSERT INTO agent_runs VALUES ('run', 'workflow.premise');
         INSERT INTO graph_proposals VALUES ('proposal', '{}');"#,
    )
    .unwrap();
    for (index, kind) in [
        "agent_run",
        "agent_tool_call",
        "agent_tool_result",
        "graph_proposal",
    ]
    .iter()
    .enumerate()
    {
        conn.execute(
            "INSERT INTO object_revisions
                (id, object_kind, object_id, change_event_id, sort_order, operation)
             VALUES (?1, ?2, 'x', '00000000-0000-4000-8000-000000000001', ?3, 'create')",
            params![Uuid::new_v4().to_string(), kind, index as i64],
        )
        .unwrap();
    }
    drop(conn);
    let (loaded, _) = crate::persistence::load_project(&path).await.unwrap();
    crate::persistence::save_project(&loaded, &path, None)
        .await
        .unwrap();
    let conn = crate::sqlite::open_write_connection(&path).unwrap();
    let order = StoryOrder::load(&conn).unwrap();
    assert!(order.by_node(&scene_id).is_some());

    let review =
        crate::change_review_projection::load_change_review_projection_envelope(&conn).unwrap();
    let old = review
        .payload
        .changes
        .iter()
        .find(|change| change.event.summary == "old run")
        .unwrap();
    assert_eq!(old.event.kind, ChangeEventKind::AgentWorkflow);
    assert_eq!(old.revisions.len(), 4);
    let kept: u32 = conn
        .query_row(
            "SELECT (SELECT count(*) FROM agent_runs) + (SELECT count(*) FROM graph_proposals)",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(kept, 2);
}

/// Statements came later than the other tables.
#[test]
fn a_project_with_story_memory_gains_the_table_of_statements() {
    let mut story = Story::new(2);
    let kept = story.set(Ai, draft("mara", Kind::Health, "cut hand", 1));
    story
        .conn
        .execute_batch("DROP TABLE story_fact_statements")
        .unwrap();
    super::super::create_schema(&story.conn).unwrap();
    let statements: i64 = story
        .conn
        .query_row("SELECT count(*) FROM story_fact_statements", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(statements, 0);
    assert_eq!(story.by_number(kept).source, Ai);
}
