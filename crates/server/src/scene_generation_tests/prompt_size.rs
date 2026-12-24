//! How large the prompt gets in a large project. Sizes are characters, with
//! tokens estimated at four characters each; no tokenizer is run.
use eidetic_core::contracts::*;

use super::model::{Model, gaps};
use super::world::World;
use crate::scene_prompt::{budget, cost};
use crate::story_memory::service::record_facts;

const SCENES: usize = 120;
const PEOPLE: usize = 150;
const TARGET: usize = 60;
const LINE: &str = "The writer's own line in this scene, kept whatever happens.";

/// 120 scenes, 200 bible entries of three fields, 400 facts, and twelve lines
/// in each scene around the target.
async fn large_world() -> World {
    let notes: Vec<String> = (1..=SCENES)
        .map(|scene| {
            format!(
                "Person{} Lane and Person{} Lane argue at the Old Pier about Object {}.",
                scene % PEOPLE,
                (scene * 7 + 1) % PEOPLE,
                scene % 40
            )
        })
        .collect();
    let world = World::new(&notes).await;
    world.add_entry("pier", "location", "Old Pier").await;
    for person in 0..PEOPLE {
        let id = format!("p{person}");
        world
            .add_entry(&id, "character", &format!("Person{person} Lane"))
            .await;
        for (key, value) in [
            ("tagline", "works the ferry and mends nets in winter"),
            (
                "motivation",
                "short sentences, never swears, trails off when lying",
            ),
            (
                "summary",
                "left the island at nineteen and came back with debts nobody mentions",
            ),
        ] {
            world.field(&id, key, value).await;
        }
    }
    for object in 0..40 {
        world
            .add_entry(&format!("o{object}"), "prop", &format!("Object {object}"))
            .await;
    }
    for batch in 0..40 {
        let facts = (0..10)
            .map(|index| {
                let n = batch * 10 + index;
                let mut fact = StoryFactDraft::new(
                    super::world::entry(&format!("p{}", n % PEOPLE)),
                    [
                        StoryFactKind::Trait,
                        StoryFactKind::Knows,
                        StoryFactKind::Goal,
                    ][n % 3],
                    format!("detail number {n} of the story"),
                );
                fact.from_scene = Some(world.scenes[n % (TARGET - 2)]);
                fact.stated_scene = fact.from_scene;
                fact
            })
            .collect();
        record_facts(
            &world.state,
            CommandEnvelope::new(RecordStoryFactsCommand {
                source: if batch % 2 == 0 {
                    StoryFactSource::Writer
                } else {
                    StoryFactSource::Ai
                },
                facts,
                origin: None,
            }),
        )
        .await
        .unwrap();
    }
    world.line(TARGET, ScriptBlockKind::Action, LINE).await;
    for scene in (TARGET - 3..=TARGET + 3).filter(|scene| *scene != TARGET) {
        for line in 0..12 {
            world
                .line(
                    scene,
                    ScriptBlockKind::Action,
                    &format!("Line {line} of scene {scene}. Rain runs down the window and nobody answers the telephone.\n\n"),
                )
                .await;
        }
    }
    world
}

#[tokio::test]
async fn a_large_project_keeps_the_scene_prompt_within_its_budget() {
    let mut world = large_world().await;
    let target = world.scenes[TARGET - 1];
    let must = world
        .record(
            StoryFactSource::Writer,
            world.fact("p60", StoryFactKind::Health, "one good eye", 1),
        )
        .await;
    assert_eq!(must.source, StoryFactSource::Writer);
    world.state.ai_config.lock().max_tokens = 256;
    let kept = [
        "Person60 Lane and Person121 Lane argue at the Old Pier about Object 20.",
        "Person60 Lane, health: one good eye",
        "trait: detail number 360 of the story (since S13, writer)",
    ];
    // What is still there as the room shrinks, from the least needed upwards.
    let shed = [
        "of scene 62",
        "of scene 58",
        "of scene 61",
        "of scene 59",
        "What part 12 is about.",
    ];
    let mut sizes = Vec::new();
    for room in [12_000, 2_600, 1_900, 1_500, 1_150, 1_000] {
        world.state.ai_config.lock().context_tokens = 256 + 256 + room;
        assert_eq!(budget(&world.state.ai_config.lock()), room);
        let preview = crate::ai_service::preview_ai_context(&world.state, target.0)
            .await
            .unwrap();
        let prompt = format!("{}\n\n=====\n\n{}", preview.system, preview.user);
        let size = prompt.chars().count();
        println!(
            "room for {room}: {size} characters, about {} tokens",
            size.div_ceil(4)
        );
        assert!(cost(&prompt) <= room + 10, "{room}: {}", cost(&prompt));
        for text in kept.iter().chain(&[LINE]) {
            assert_eq!(prompt.matches(text).count(), 1, "{room}: {text}");
        }
        let left: Vec<bool> = shed.iter().map(|text| prompt.contains(text)).collect();
        assert!(left.is_sorted(), "{room}: {left:?}");
        sizes.push(size);
        if let (12_000, Ok(path)) = (room, std::env::var("KEEP_PROMPT")) {
            std::fs::write(path, prompt).unwrap();
        }
    }
    assert!(sizes.is_sorted_by(|a, b| a >= b));

    // A scene written from a shortened prompt is saved, with receipts of what
    // was sent and nothing else.
    let model = Model::serve(&world, [], &[&gaps(&["New.", ""]), &gaps(&["Newer.", ""])]);
    for room in [1_900, 1_000] {
        {
            let mut config = world.state.ai_config.lock();
            config.max_tokens = 256;
            config.context_tokens = 256 + 256 + room;
        }
        world.generate(TARGET).await.unwrap();
        let sent = model.prose().pop().unwrap();
        let command: String = world.sql(
            "SELECT payload_json FROM commands WHERE payload_type = 'script.generate_block'
             ORDER BY rowid DESC LIMIT 1",
        );
        let saved: GenerateScriptBlockCommand = serde_json::from_str(&command).unwrap();
        let shown = |text: &str| assert!(sent.contains(text), "{room}: {text}");
        saved
            .script_inputs
            .iter()
            .flatten()
            .for_each(|input| shown(&input.text));
        saved
            .timeline_title_inputs
            .iter()
            .flatten()
            .for_each(|input| shown(&input.name));
        saved
            .bible_node_name_inputs
            .iter()
            .flatten()
            .for_each(|input| shown(&input.name));
        saved
            .ancestor_notes_inputs
            .iter()
            .flatten()
            .for_each(|input| shown(&input.notes));
        for input in saved.bible_inputs.iter().flatten() {
            shown(&format!("{}: ", input.field_key.as_str()));
        }
        for fact in &saved.story.unwrap().given {
            shown(&format!("F{fact} "));
        }
    }
    assert!(world.text(TARGET).contains("Newer."));

    // Too small for what must be there: say so, and ask for no prose.
    let model = Model::serve(&world, [], &[]);
    {
        let mut config = world.state.ai_config.lock();
        config.max_tokens = 256;
        config.context_tokens = 256 + 256 + 400;
        config.plan_scenes = false;
    }
    let error = world.generate(TARGET).await.unwrap_err();
    assert!(error.contains("Raise the context size"), "{error}");
    assert!(model.prose().is_empty());
}
