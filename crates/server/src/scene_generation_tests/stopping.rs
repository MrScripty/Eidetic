//! Stopping a run leaves the screenplay and story memory as they were.
use eidetic_core::timeline::node::ContentStatus;
use serde_json::json;

use super::model::{Model, done, settles};
use super::story::{fact, harbour};
use crate::ai_generation_service::{restore_interrupted, stop_generations};
use crate::fill_gaps::{FillItemState, FillRequest, FillRunState};
use crate::state::ServerEvent;

#[tokio::test]
async fn closing_the_project_stops_a_run_and_leaves_nothing_of_the_unsaved_scene() {
    let mut world = harbour(&["Mara waits.", "Mara leaves.", "Jonas sails."]).await;
    let model = Model::serve(
        &world,
        [
            settles("S1", json!([fact("Mara", "health", "cut hand")])),
            done(),
        ],
        &["One.", "Two.", "Three."],
    );
    model.hold();
    world.fill(FillRequest::default()).await.unwrap();
    model.asked_for_prose(1).await;
    let mut events = world.state.events_tx.subscribe();
    let gate = world.state.project_session_gate.clone().lock_owned().await;
    stop_generations(&world.state).await;
    drop(gate);
    model.release();
    assert!(matches!(
        events.try_recv(),
        Ok(ServerEvent::GenerationError { node_id, .. }) if node_id == world.scenes[0].0
    ));
    let run = std::iter::from_fn(|| events.try_recv().ok()).find_map(|event| match event {
        ServerEvent::FillChanged { run } => Some(run),
        _ => None,
    });
    let run = run.expect("the run's end is announced");
    assert_eq!(run.state, FillRunState::Stopped);
    assert!(
        run.items
            .iter()
            .all(|item| item.state == FillItemState::Waiting)
    );
    // The next project does not inherit it.
    assert!(crate::fill_gaps::fill_status(&world.state).is_none());
    assert!(world.state.generating.lock().is_empty());
    assert!(world.facts().is_empty());
    assert!((1..=3).all(|scene| world.blocks(scene).is_empty()));
    let status: String =
        world.sql("SELECT content_json ->> 'status' FROM nodes WHERE name = 'Scene 1'");
    assert_eq!(status, "NotesOnly");
    // Nothing went on to the next scene, and generating again works.
    assert_eq!(model.prose().len(), 1);
    world.generate(1).await.unwrap();
    assert_eq!(world.text(1), "Two.");
}

#[tokio::test]
async fn a_scene_left_marked_as_generating_is_restored_on_open() {
    let world = harbour(&["Mara waits.", ""]).await;
    let conn = crate::sqlite::open_write_connection(&world.path).unwrap();
    for scene in &world.scenes {
        crate::timeline_node_store::update_node_content_status(
            &conn,
            *scene,
            ContentStatus::Generating,
        )
        .unwrap();
    }
    drop(conn);
    let mut restored = restore_interrupted(world.path.clone()).await;
    restored.sort_by_key(|(id, _)| *id != world.scenes[0]);
    assert_eq!(
        restored,
        [
            (world.scenes[0], ContentStatus::NotesOnly),
            (world.scenes[1], ContentStatus::Empty)
        ]
    );
}
