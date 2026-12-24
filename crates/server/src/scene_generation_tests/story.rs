//! What one scene settles reaches the next, and only with a saved scene.
use eidetic_core::contracts::*;
use serde_json::{Value, json};

use super::model::{Model, done, gaps, settles};
use super::world::World;
use crate::fill_gaps::FillRequest;
use crate::state::ServerEvent;

pub(super) async fn harbour(notes: &[&str]) -> World {
    let notes: Vec<String> = notes.iter().map(|note| (*note).to_owned()).collect();
    let world = World::new(&notes).await;
    world.add_entry("mara", "character", "Mara Voss").await;
    world.add_entry("jonas", "character", "Jonas Lind").await;
    world.add_entry("pier", "location", "Old Pier").await;
    world.add_entry("key", "prop", "Brass Key").await;
    world.field("mara", "tagline", "never swears").await;
    world
}

pub(super) fn fact(about: &str, kind: &str, value: &str) -> Value {
    json!({"about": about, "kind": kind, "value": value})
}

fn planned(events: &[ServerEvent]) -> (Vec<String>, Vec<String>, Option<String>) {
    events
        .iter()
        .find_map(|event| match event {
            ServerEvent::GenerationPlanned {
                settles,
                questions,
                problem,
                ..
            } => Some((settles.clone(), questions.clone(), problem.clone())),
            _ => None,
        })
        .expect("the plan is announced")
}

#[tokio::test]
async fn what_scene_one_settles_is_in_the_prompt_for_scene_two() {
    let mut world = harbour(&[
        "Mara finds the Brass Key under the Old Pier.",
        "Mara meets Jonas and asks him about the boat.",
    ])
    .await;
    world
        .record(
            StoryFactSource::Writer,
            world.fact("jonas", StoryFactKind::Trait, "afraid of water", 0),
        )
        .await;
    world.line(2, ScriptBlockKind::Character, "JONAS").await;
    world
        .line(2, ScriptBlockKind::Dialogue, "You're early.")
        .await;
    let model = Model::serve(
        &world,
        [
            settles("S1", json!([fact("Mara", "holds", "Brass Key")])),
            done(),
            settles("S2", json!([fact("Mara", "knows", "Jonas sold the boat")])),
            done(),
        ],
        &[
            "Mara lifts a plank and finds a key.",
            &gaps(&["Mara waits by the ferry.", "", "He looks at the water."]),
        ],
    );

    let events = world.generate(1).await.unwrap();
    assert_eq!(
        planned(&events),
        (vec!["Mara Voss holds Brass Key".into()], vec![], None)
    );
    let first = &model.prose()[0];
    assert!(first.contains(
        "What this scene settles. Make each of these true on the page:\n- Mara Voss holds Brass Key\n"
    ));
    assert_eq!(world.facts()[1], "current ai Mara Voss holds Brass Key");
    // The text and its fact are one change.
    let one_change: i64 = world.sql(
        "SELECT count(DISTINCT c.id) FROM story_facts f
         JOIN change_events e ON e.id = f.created_event_id
         JOIN commands c ON c.id = e.command_id AND c.payload_type = 'script.generate_block'
         JOIN script_blocks b ON b.updated_event_id = e.id
         JOIN story_fact_statements t ON t.event_id = e.id AND t.fact = f.number
         WHERE f.source = 'ai'",
    );
    assert_eq!(one_change, 1);

    world.generate(2).await.unwrap();
    let second = &model.prose()[1];
    assert!(
        second.contains("F2 Mara Voss holds Brass Key (since S1, AI)"),
        "{second}"
    );
    assert!(second.contains("F1 Jonas Lind, trait: afraid of water (from the start, writer)"));
    assert!(second.contains("Mara Voss, tagline: never swears"));
    assert!(model.plans()[2].contains("F2 Mara Voss holds Brass Key"));
    // Each thing the scene must respect is there once.
    for once in [
        "Mara meets Jonas and asks him about the boat.",
        "Mara lifts a plank and finds a key.",
        "You're early.",
        "afraid of water",
        "never swears",
        "holds Brass Key",
    ] {
        assert_eq!(second.matches(once).count(), 1, "{once}\n{second}");
    }
    assert!(!second.contains("not screenplay format") && !second.contains("30-minute"));
    let receipt: String = world.sql(
        "SELECT group_concat(fact) FROM (SELECT fact FROM story_scene_receipts WHERE scene = 2 ORDER BY fact)",
    );
    assert_eq!(receipt, "1,2");
    let one_change: i64 = world.sql(
        "SELECT count(DISTINCT r.event_id) FROM story_scene_receipts r
         JOIN script_blocks b ON b.updated_event_id = r.event_id
         JOIN story_facts f ON f.created_event_id = r.event_id WHERE f.number = 3",
    );
    assert_eq!(one_change, 1);
    // Exactly what was sent is on record.
    let sent: String = world.sql(
        "SELECT payload_json FROM commands WHERE payload_type = 'script.generate_block'
         ORDER BY rowid DESC LIMIT 1",
    );
    let sent: GenerateScriptBlockCommand = serde_json::from_str(&sent).unwrap();
    let brief = sent.story.unwrap().brief;
    assert!(second.contains(&brief) && brief.contains("holds Brass Key"));
    assert_eq!((model.plans().len(), model.prose().len()), (4, 2));
    if let Ok(path) = std::env::var("KEEP_EXAMPLE") {
        std::fs::write(path, second).unwrap();
    }
}

#[tokio::test]
async fn a_scene_is_written_from_its_brief_when_planning_fails() {
    let mut world = harbour(&["Mara waits at the Old Pier."]).await;
    world
        .record(
            StoryFactSource::Writer,
            world.fact("mara", StoryFactKind::Health, "broken wrist", 0),
        )
        .await;
    let model = Model::serve(
        &world,
        [(401, json!({"error": {"message": "no such model"}}))],
        &["Mara waits."],
    );
    let events = world.generate(1).await.unwrap();
    let (settles, questions, problem) = planned(&events);
    assert!(settles.is_empty() && questions.is_empty());
    assert!(problem.unwrap().contains("no such model"));
    assert!(model.prose()[0].contains("broken wrist"));
    assert!(!model.prose()[0].contains("What this scene settles"));
    assert_eq!(world.text(1), "Mara waits.");
    assert_eq!(world.facts().len(), 1);
}

#[tokio::test]
async fn a_plan_cut_short_keeps_what_it_had() {
    let mut world = harbour(&["Mara waits at the Old Pier."]).await;
    let look = || {
        let (status, mut reply) = settles("S1", json!([]));
        reply["choices"][0]["message"]["tool_calls"][0]["function"] =
            json!({"name": "look_up", "arguments": "{\"about\": [\"Mara\"], \"scene\": \"S1\"}"});
        (status, reply)
    };
    let mut plans = vec![settles(
        "S1",
        json!([fact("Mara", "health", "broken wrist")]),
    )];
    plans.extend(std::iter::repeat_with(look).take(12));
    let model = Model::serve(&world, plans, &["Mara falls."]);
    let events = world.generate(1).await.unwrap();
    let (settles, _, problem) = planned(&events);
    assert_eq!(settles, ["Mara Voss, health: broken wrist"]);
    assert!(problem.unwrap().contains("ran out of"));
    assert!(model.plans().len() <= 8);
    assert_eq!(
        world.facts(),
        ["current ai Mara Voss, health: broken wrist"]
    );
}

#[tokio::test]
async fn planning_can_be_turned_off() {
    let mut world = harbour(&["Mara waits at the Old Pier."]).await;
    let model = Model::serve(&world, [], &["Mara waits."]);
    world.state.ai_config.lock().plan_scenes = false;
    world.generate(1).await.unwrap();
    assert_eq!((model.plans().len(), model.prose().len()), (0, 1));
    let receipts: i64 =
        world.sql("SELECT count(*) FROM commands WHERE payload_type = 'script.generate_block'");
    assert_eq!(receipts, 1);
}

#[tokio::test]
async fn blank_lines_around_an_answer_do_not_reach_the_script() {
    let mut world = harbour(&["Mara waits at the Old Pier."]).await;
    let _model = Model::serve(&world, [], &["\nMara waits.\n\n\nRain.\n\n", " \n\n"]);
    world.state.ai_config.lock().plan_scenes = false;
    world.generate(1).await.unwrap();
    assert_eq!(world.text(1), "Mara waits.\n\n\nRain.");
    assert!(world.generate(1).await.is_err(), "blank lines are no scene");
    assert_eq!(world.text(1), "Mara waits.\n\n\nRain.");
}

#[tokio::test]
async fn refused_prose_leaves_no_facts() {
    let mut world = harbour(&["Mara finds the Brass Key."]).await;
    world.line(1, ScriptBlockKind::Action, "Rain.").await;
    let model = Model::serve(
        &world,
        [settles("S1", json!([fact("Mara", "holds", "Brass Key")]))],
        &["no gaps", "still no gaps"],
    );
    let error = world.generate(1).await.unwrap_err();
    assert!(error.contains("could not be fitted"), "{error}");
    assert_eq!(model.prose().len(), 2);
    assert!(world.facts().is_empty());
    assert_eq!(world.text(1), "Rain.");
    let receipts: i64 = world.sql("SELECT count(*) FROM story_scene_receipts");
    assert_eq!(receipts, 0);
}

#[tokio::test]
async fn a_fact_against_the_writers_becomes_a_question_and_is_left_out() {
    let mut world = harbour(&["Mara and Jonas talk.", "Jonas leaves."]).await;
    world
        .record(
            StoryFactSource::Writer,
            world.fact("jonas", StoryFactKind::Life, "alive", 0),
        )
        .await;
    let kills = || settles("S1", json!([fact("Jonas", "life", "dead")]));
    let model = Model::serve(&world, [kills(), done()], &["They talk."]);
    let events = world.generate(1).await.unwrap();
    let (settled, questions, problem) = planned(&events);
    assert!(settled.is_empty() && problem.is_none());
    assert_eq!(questions.len(), 1);
    let prompt = &model.prose()[0];
    assert!(prompt.contains(
        "Not decided. The writer will be asked, so write none of these as true:\n- Jonas Lind is dead"
    ), "{prompt}");
    assert!(!prompt.contains("What this scene settles"));
    assert_eq!(
        world.facts(),
        [
            "current writer Jonas Lind is alive",
            "question ai Jonas Lind is dead"
        ]
    );

    // Turned down once is enough: the next draft does not ask again.
    let asked = world.questions().await.remove(0);
    world.answer(&asked, false).await;
    model.add([kills(), done()], &["They talk again."]);
    world.generate(1).await.unwrap();
    assert!(model.prose()[1].contains("write none of these as true:\n- Jonas Lind is dead"));
    assert!(world.questions().await.is_empty());
    assert_eq!(world.facts().len(), 2);
}

#[tokio::test]
async fn a_late_answer_is_refused_when_a_fact_it_relied_on_changed() {
    let mut world = harbour(&["Mara waits at the Old Pier.", "Jonas sails."]).await;
    let model = Model::serve(&world, [], &["Mara waits.", "Mara waits."]);
    model.hold();
    world.start(1).await.unwrap();
    model.asked_for_prose(1).await;
    world
        .record(
            StoryFactSource::Writer,
            world.fact("mara", StoryFactKind::Health, "blind", 0),
        )
        .await;
    model.release();
    let error = world.finished(1).await.unwrap_err();
    assert!(
        error.contains("The story changed") && error.contains("blind"),
        "{error}"
    );
    assert!(world.blocks(1).is_empty());

    // A change that cannot matter to the scene does not stop it: someone who is
    // not in it, and something that only happens later.
    model.hold();
    world.start(1).await.unwrap();
    model.asked_for_prose(2).await;
    world
        .record(
            StoryFactSource::Writer,
            world.fact("jonas", StoryFactKind::Health, "deaf", 0),
        )
        .await;
    world
        .record(
            StoryFactSource::Writer,
            world.fact("mara", StoryFactKind::Health, "healed", 2),
        )
        .await;
    model.release();
    world.finished(1).await.unwrap();
    assert_eq!(world.text(1), "Mara waits.");
}

#[tokio::test]
async fn a_run_follows_story_order_so_each_scene_sees_the_one_before() {
    let mut world = harbour(&[
        "Mara is back at the Old Pier.",
        "Mara remembers leaving.",
        "Mara loses her ring.",
    ])
    .await;
    // The third scene happens first.
    crate::story_memory::service::set_placement(
        &world.state,
        CommandEnvelope::new(SetStoryPlacementCommand {
            scene: world.scenes[2],
            placement: Some(StoryPlacement::BeforeStory),
            expected_event_id: None,
        }),
    )
    .await
    .unwrap();
    let model = Model::serve(
        &world,
        [
            settles("S3", json!([fact("Mara", "condition", "ring lost")])),
            done(),
            settles("S1", json!([fact("Mara", "health", "sprained ankle")])),
            done(),
        ],
        &["Three.", "One.", "Two."],
    );
    let parent = world.sequences[0];
    let request = FillRequest {
        within: Some(parent.0),
        ..FillRequest::default()
    };
    world.fill(request).await.unwrap();
    world.filled().await;
    let prompts = model.prose();
    assert!(prompts[0].contains("Mara loses her ring."));
    assert!(prompts[1].contains("Mara is back") && prompts[1].contains("condition: ring lost"));
    assert!(prompts[2].contains("remembers") && prompts[2].contains("health: sprained ankle"));
    assert_eq!(world.text(3), "Three.");
}
