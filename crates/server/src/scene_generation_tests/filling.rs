//! Writing every missing scene in story order, and what is said about the rest.
use eidetic_core::contracts::*;
use serde_json::json;

use super::model::{Model, done, gaps, settles};
use super::story::{fact, harbour};
use super::world::World;
use crate::fill_gaps::{
    FillItemState, FillRequest, FillRun, FillRunState, FillScope, preview_fill, stop_fill,
};
use crate::generation_problem::GenerationProblemKind;

fn titles(scenes: &[StorySceneRef]) -> Vec<&str> {
    scenes.iter().map(|scene| scene.title.as_str()).collect()
}

fn states(run: &FillRun) -> Vec<(&str, FillItemState)> {
    run.items
        .iter()
        .map(|item| (item.scene.title.as_str(), item.state))
        .collect()
}

/// S1 is written by the AI, S2 has a line, S3 has nothing, S4 and S5 a note.
async fn half_written(model_plans: Vec<(u16, serde_json::Value)>) -> (World, Model) {
    let mut world = harbour(&["Mara waits.", "", "", "Mara leaves.", "Jonas sails."]).await;
    world.line(2, ScriptBlockKind::Action, "Rain.").await;
    let model = Model::serve(&world, [], &["Mara waits by the ferry."]);
    world.generate(1).await.unwrap();
    model.add(model_plans, &[]);
    (world, model)
}

#[tokio::test]
async fn the_missing_scenes_are_written_in_story_order_and_each_knows_the_last() {
    let (mut world, model) = half_written(vec![
        settles("S4", json!([fact("Mara", "health", "broken wrist")])),
        done(),
    ])
    .await;
    // S5 happens before S4, whatever the screen shows.
    crate::story_memory::service::set_placement(
        &world.state,
        CommandEnvelope::new(SetStoryPlacementCommand {
            scene: world.scenes[3],
            placement: Some(StoryPlacement::After {
                scene: world.scenes[4],
            }),
            expected_event_id: None,
        }),
    )
    .await
    .unwrap();
    let preview = preview_fill(&world.state, FillScope::default())
        .await
        .unwrap();
    assert_eq!(titles(&preview.ready), ["Scene 5", "Scene 4"]);
    assert_eq!(titles(&preview.with_my_lines), ["Scene 2"]);
    assert_eq!(titles(&preview.nothing_to_go_on), ["Scene 3"]);
    assert_eq!((preview.written, preview.part), (1, None));

    model.add(
        [
            done(),
            settles("S4", json!([fact("Mara", "health", "broken wrist")])),
            done(),
        ],
        &["Jonas casts off.", "Mara slips."],
    );
    let run = world.fill(FillRequest::default()).await.unwrap();
    assert_eq!(run.state, FillRunState::Running);
    let run = world.filled().await;
    assert_eq!(run.state, FillRunState::Finished);
    assert_eq!(
        states(&run),
        [
            ("Scene 3", FillItemState::Skipped),
            ("Scene 5", FillItemState::Written),
            ("Scene 4", FillItemState::Written),
        ]
    );
    let skipped = run.items[0].problem.as_ref().unwrap();
    assert_eq!(skipped.kind, GenerationProblemKind::NothingToGoOn);
    assert_eq!(world.text(5), "Jonas casts off.");
    assert_eq!(world.text(2), "Rain.");
    // Written scenes are never written again.
    assert_eq!(world.text(1), "Mara waits by the ferry.");
    // The AI writing the scenes around it does not make a scene out of date.
    // The writer changing one does, for the scenes that were written from it.
    assert_eq!(world.changed_scenes(), [0_usize; 0]);
    world.rewrite(5, "Jonas stays ashore.").await;
    assert_eq!(world.changed_scenes(), [4]);
    world.rewrite(1, "Mara is late for the ferry.").await;
    assert_eq!(world.changed_scenes(), [4, 5]);
    // Undoing both edits leaves the scenes as they were read.
    world.rewrite(1, "Mara waits by the ferry.").await;
    assert_eq!(world.changed_scenes(), [4]);
    world.rewrite(5, "Jonas casts off.").await;
    assert_eq!(world.changed_scenes(), [0_usize; 0]);
    // Nothing is left that could be written without asking.
    assert!(world.fill(FillRequest::default()).await.is_err());
}

#[tokio::test]
async fn the_writers_own_scenes_are_filled_only_when_asked_and_only_in_the_part_named() {
    let (mut world, model) = half_written(Vec::new()).await;
    model.add([], &[&gaps(&["A gull.", "She waits."])]);
    let part = FillRequest {
        within: Some(world.scenes[1].0),
        around_my_lines: true,
    };
    let run = world.fill(part).await.unwrap();
    assert_eq!(run.part.as_deref(), Some("Scene 2"));
    let run = world.filled().await;
    assert_eq!(states(&run), [("Scene 2", FillItemState::Written)]);
    let text = world.text(2);
    assert!(text.contains("A gull.") && text.contains("Rain."), "{text}");
    assert!(world.blocks(4).is_empty());
}

#[tokio::test]
async fn stopping_keeps_finished_scenes_and_leaves_the_rest_as_they_were() {
    let (mut world, model) = half_written(Vec::new()).await;
    model.add([], &["Mara slips away.", "Never saved."]);
    world.fill(FillRequest::default()).await.unwrap();
    world.finished(1).await.unwrap();
    // Hold the next answer, whether or not it was asked for yet.
    model.hold();
    model.asked_for_prose(2).await;
    let run = stop_fill(&world.state).await.unwrap();
    model.release();
    assert_eq!(run.state, FillRunState::Stopped);
    assert_eq!(run.items[1].state, FillItemState::Written);
    assert_eq!(world.text(4), "Mara slips away.");
    if run.items[2].state == FillItemState::Waiting {
        assert!(world.blocks(5).is_empty());
    }
    assert!(world.state.generating.lock().is_empty());
    // One scene can be written again, and another run can start.
    world.generate(4).await.unwrap();
}

#[tokio::test]
async fn a_run_halts_when_the_model_is_gone_and_skips_what_the_writer_took_over() {
    let (mut world, _model) = half_written(Vec::new()).await;
    world.state.ai_config.lock().base_url = "http://127.0.0.1:9/v1".into();
    world.fill(FillRequest::default()).await.unwrap();
    let run = world.filled().await;
    assert_eq!(run.state, FillRunState::Halted);
    assert_eq!(
        states(&run),
        [
            ("Scene 3", FillItemState::Skipped),
            ("Scene 4", FillItemState::Failed),
            ("Scene 5", FillItemState::Waiting),
        ]
    );
    assert_eq!(
        run.items[1].problem.as_ref().unwrap().kind,
        GenerationProblemKind::ModelUnavailable
    );

    let model = Model::serve(&world, [], &["Mara leaves."]);
    model.hold();
    world.fill(FillRequest::default()).await.unwrap();
    model.asked_for_prose(1).await;
    assert_eq!(
        world.start(1).await.unwrap_err(),
        "generation already in progress"
    );
    world.line(5, ScriptBlockKind::Action, "I sail.").await;
    model.release();
    let run = world.filled().await;
    assert_eq!(run.state, FillRunState::Finished);
    assert_eq!(run.items[2].state, FillItemState::Skipped);
    assert_eq!(world.text(5), "I sail.");
}
