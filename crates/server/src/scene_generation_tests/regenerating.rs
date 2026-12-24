//! Writing a scene again retires what only its old draft said.
use eidetic_core::contracts::*;
use serde_json::json;

use super::model::{Model, done, settles};
use super::story::{fact, harbour};
use crate::fill_gaps::FillRequest;

#[tokio::test]
async fn regenerating_retires_the_old_drafts_facts_and_no_others() {
    let mut world = harbour(&[
        "Mara and Jonas argue at the Old Pier.",
        "Mara leaves with Jonas.",
    ])
    .await;
    world
        .record(
            StoryFactSource::Writer,
            world.fact("mara", StoryFactKind::Trait, "stubborn", 1),
        )
        .await;
    let model = Model::serve(
        &world,
        [
            settles(
                "S1",
                json!([
                    fact("Mara", "health", "cut hand"),
                    fact("Mara", "condition", "coat torn"),
                    fact("Jonas", "condition", "boots lost"),
                    fact("Jonas", "health", "black eye"),
                ]),
            ),
            done(),
            settles("S2", json!([fact("Jonas", "condition", "boots lost")])),
            done(),
        ],
        &["Draft one.", "Scene two."],
    );
    world.generate(1).await.unwrap();
    world.generate(2).await.unwrap();
    // Jonas's boots are one fact, stated by both scenes.
    assert_eq!(world.facts().len(), 5);
    // The writer takes the coat over as their own.
    let coat = world
        .record(
            StoryFactSource::Writer,
            world.fact("mara", StoryFactKind::Condition, "coat torn", 1),
        )
        .await;

    model.add(
        [
            settles("S1", json!([fact("Jonas", "health", "black eye")])),
            done(),
        ],
        &["Draft two."],
    );
    world.generate(1).await.unwrap();
    let planning = &model.plans()[4];
    assert!(
        planning.contains("being replaced set these") && planning.contains("cut hand"),
        "{planning}"
    );
    let prompt = &model.prose()[2];
    assert!(
        !prompt.contains("cut hand") && !prompt.contains("Draft one."),
        "{prompt}"
    );
    assert_eq!(
        world.facts(),
        [
            "current writer Mara Voss, trait: stubborn",
            "retired ai Mara Voss, health: cut hand",
            "retired ai Mara Voss, condition: coat torn",
            "current ai Jonas Lind, condition: boots lost",
            "current ai Jonas Lind, health: black eye",
            "current writer Mara Voss, condition: coat torn",
        ]
    );
    assert_eq!(coat.source, StoryFactSource::Writer);
    // Scene 2 is now where the script says so.
    let stated: i64 = world.sql("SELECT stated_scene FROM story_facts WHERE number = 4");
    assert_eq!(stated, 2);
    let retired_in: String = world.sql(
        "SELECT c.payload_type FROM story_facts f JOIN change_events e ON e.id = f.updated_event_id
         JOIN commands c ON c.id = e.command_id WHERE f.number = 2",
    );
    assert_eq!(retired_in, "script.generate_block");
}

#[tokio::test]
async fn an_accepted_question_survives_a_new_draft() {
    let mut world = harbour(&["Mara and Jonas talk."]).await;
    world
        .record(
            StoryFactSource::Writer,
            world.fact("jonas", StoryFactKind::Life, "alive", 0),
        )
        .await;
    let model = Model::serve(
        &world,
        [
            settles("S1", json!([fact("Jonas", "life", "dead")])),
            done(),
        ],
        &["They talk.", "They talk again."],
    );
    world.generate(1).await.unwrap();
    let asked = world.questions().await.remove(0);
    world.answer(&asked, true).await;
    world.generate(1).await.unwrap();
    assert_eq!(model.prose().len(), 2);
    assert_eq!(world.facts()[1], "current writer Jonas Lind is dead");
}

#[tokio::test]
async fn without_a_new_plan_the_old_facts_stay_and_are_shown() {
    let mut world = harbour(&["Mara waits."]).await;
    let model = Model::serve(
        &world,
        [
            settles("S1", json!([fact("Mara", "health", "cut hand")])),
            done(),
        ],
        &["Draft one.", "Draft two."],
    );
    world.generate(1).await.unwrap();
    model.add([(401, json!({"error": {"message": "gone"}}))], &[]);
    world.generate(1).await.unwrap();
    assert!(
        model.prose()[1]
            .contains("Already planned for this scene (AI):\nF1 Mara Voss, health: cut hand")
    );
    assert_eq!(world.facts(), ["current ai Mara Voss, health: cut hand"]);
    assert_eq!(world.text(1), "Draft two.");
}

#[tokio::test]
async fn beats_of_one_scene_share_its_memory_and_answer_for_their_own_facts() {
    let mut world = harbour(&["Mara and Jonas argue.", "Jonas leaves."]).await;
    let first = world.add_beat(1, 0, "Mara hides the Brass Key.");
    let second = world.add_beat(1, 1, "Jonas finds out.");
    let model = Model::serve(
        &world,
        [
            settles("S1", json!([fact("Mara", "holds", "Brass Key")])),
            done(),
            settles("S1", json!([fact("Jonas", "health", "cut hand")])),
            done(),
        ],
        &["Mara hides it.", "Jonas shouts."],
    );
    let scene = world.scenes[0];
    let request = FillRequest {
        within: Some(scene.0),
        ..FillRequest::default()
    };
    world.fill(request).await.unwrap();
    world.filled().await;
    let prompt = &model.prose()[1];
    assert!(model.plans()[2].contains("Plan only the beat \"Beat 2\""));
    assert!(prompt.contains("Write the screenplay for the following beat"));
    assert!(prompt.contains("Already planned for this scene (AI):\nF1 Mara Voss holds Brass Key"));
    for once in [
        "Mara and Jonas argue.",
        "Jonas finds out.",
        "Mara hides it.",
    ] {
        assert_eq!(prompt.matches(once).count(), 1, "{once}\n{prompt}");
    }

    model.add([], &["Mara sits."]);
    world.generate(first).await.unwrap();
    assert_eq!(
        world.facts(),
        [
            "retired ai Mara Voss holds Brass Key",
            "current ai Jonas Lind, health: cut hand"
        ]
    );
    assert_eq!(world.text(second), "Jonas shouts.");
}
