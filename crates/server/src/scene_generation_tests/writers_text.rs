//! The writer's words: what a scene may start from, and that they never change.
use eidetic_core::contracts::*;
use serde_json::json;

use super::model::{Model, done, gaps, settles};
use super::story::{fact, harbour};
use super::world::World;

const NOTHING: &str =
    "There is nothing to go on yet. Write a line in this scene or a note about it, then generate.";

#[tokio::test]
async fn a_line_or_a_note_is_enough_to_generate_a_scene() {
    let mut world = harbour(&["", "Mara waits.", ""]).await;
    let line = "  \"Where's the boat?\" — 雨 \u{1f327}  ";
    world.line(1, ScriptBlockKind::Dialogue, line).await;
    let model = Model::serve(&world, [], &[&gaps(&["Mara looks up.", ""]), "Mara waits."]);
    world.generate(1).await.unwrap();
    world.generate(2).await.unwrap();
    assert_eq!(world.generate(3).await.unwrap_err(), NOTHING);

    let prompts = model.prose();
    assert!(
        prompts[0].contains("The writer left no note for this scene."),
        "{}",
        prompts[0]
    );
    assert!(prompts[0].contains(line));
    assert!(!prompts[1].contains("left no note"));
    for prompt in &prompts {
        assert!(
            !prompt.contains("NOTES:\n\n") && !prompt.contains("no notes"),
            "{prompt}"
        );
    }
    assert!(
        world
            .blocks(1)
            .iter()
            .any(|block| block.block.text.contains(line))
    );
}

#[tokio::test]
async fn a_batch_follows_the_same_rule_and_goes_on_past_an_empty_scene() {
    let mut world = harbour(&["", "", "Mara leaves."]).await;
    world.line(2, ScriptBlockKind::Action, "Rain.").await;
    let model = Model::serve(&world, [], &[&gaps(&["Mara waits.", ""]), "Mara leaves."]);
    let parent = world.sequences[0];
    world.start_batch(parent).await;
    assert_eq!(world.finished(3).await.unwrap_err(), NOTHING);
    assert_eq!(model.prose().len(), 2);
    assert!(world.blocks(1).is_empty());
    assert!(world.text(2).contains("Mara waits.") && world.text(3) == "Mara leaves.");
}

#[tokio::test]
async fn an_outline_still_needs_a_note() {
    let mut world = harbour(&["Mara waits."]).await;
    let conn = crate::sqlite::open_write_connection(&world.path).unwrap();
    conn.execute(
        "UPDATE nodes SET content_json = json_set(content_json, '$.notes', '') WHERE level = 'Sequence'",
        [],
    )
    .unwrap();
    world.scenes[0] = world.sequences[0];
    assert_eq!(world.generate(1).await.unwrap_err(), "node has no notes");
}

fn writers_words(world: &World) -> Vec<String> {
    let conn = crate::sqlite::open_write_connection(&world.path).unwrap();
    let segment = crate::script_scene_layout::segment_id(world.scenes[0]);
    let blocks = crate::script_store::load_blocks(&conn, &segment).unwrap();
    crate::script_scene_layout::SceneLayout::read(&blocks)
        .unwrap()
        .receipt()
        .unwrap()
        .anchors
        .into_iter()
        .map(|anchor| anchor.text)
        .collect()
}

#[tokio::test]
async fn the_writers_passages_of_every_kind_stay_byte_for_byte_through_repeated_drafts() {
    let mut world = harbour(&["Mara and Jonas argue."]).await;
    let written = [
        (ScriptBlockKind::SceneHeading, "INT. OLD PIER - NIGHT"),
        (
            ScriptBlockKind::Action,
            "Rain,\tsideways.  Then — nothing. 雨\n",
        ),
        (ScriptBlockKind::Character, "MARA"),
        (ScriptBlockKind::Parenthetical, "(not  looking up)"),
        (
            ScriptBlockKind::Dialogue,
            "You said Tuesday…\nIt's Thursday.",
        ),
    ];
    for (kind, text) in &written {
        world.line(1, kind.clone(), text).await;
    }
    let before = writers_words(&world);
    assert_eq!(before.len(), written.len());
    let model = Model::serve(&world, [], &[]);
    for draft in 1..=3 {
        let new = |gap: usize| format!("Draft {draft}, gap {gap}.");
        let texts: Vec<String> = (1..=written.len() + 1).map(new).collect();
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        model.add(
            [
                settles(
                    "S1",
                    json!([fact("Mara", "condition", &format!("coat torn {draft}"))]),
                ),
                done(),
            ],
            &[&gaps(&texts)],
        );
        world.generate(1).await.unwrap();
        assert_eq!(writers_words(&world), before, "draft {draft}");
        let prompt = model.prose().pop().unwrap();
        for text in &before {
            assert_eq!(prompt.matches(text.as_str()).count(), 1, "{text}\n{prompt}");
        }
        assert!(!prompt.contains("Draft "), "{prompt}");
        assert!(world.text(1).contains(&format!("Draft {draft}, gap 1.")));
    }
    // One draft's facts are current: the last one's.
    assert_eq!(
        world
            .facts()
            .iter()
            .filter(|fact| fact.starts_with("current"))
            .count(),
        1
    );
}

#[tokio::test]
async fn a_writers_line_against_a_known_fact_becomes_a_question_without_a_model_call() {
    let mut world = harbour(&[
        "Jonas drowns.",
        "Mara is not alive.",
        "Is Mara alive? Mara says \"Jonas is alive\".",
    ])
    .await;
    for (who, value) in [("jonas", "dead"), ("mara", "alive")] {
        world
            .record(
                StoryFactSource::Ai,
                world.fact(who, StoryFactKind::Life, value, 1),
            )
            .await;
    }
    world.line(2, ScriptBlockKind::Character, "JONAS").await;
    world
        .line(2, ScriptBlockKind::Dialogue, "Mara is dead.")
        .await;
    let answer = gaps(&["", "", "Rain."]);
    let model = Model::serve(&world, [], &[&answer, &answer, "Rain."]);
    world.generate(2).await.unwrap();
    assert_eq!(
        world.facts()[2..],
        [
            "question imported Mara Voss is dead",
            "question imported Jonas Lind is alive"
        ]
    );
    let asked = world.questions().await;
    assert_eq!((asked[0].disputes, asked[1].disputes), (Some(2), Some(1)));
    let prompt = &model.prose()[0];
    assert!(
        prompt.contains("Mara Voss is dead - disagrees with F2"),
        "{prompt}"
    );
    assert_eq!((model.plans().len(), model.prose().len()), (1, 1));

    // Not asked again while open or once turned down, nor for a question or a quote.
    world.answer(&asked[0], false).await;
    world.generate(2).await.unwrap();
    world.generate(3).await.unwrap();
    assert_eq!(world.facts().len(), 4);
}

/// Save a scene as the page editor does: every element of it, in one command.
async fn save_page(world: &World, elements: &[(ScriptBlockKind, &str)]) {
    let saved = world.blocks(1);
    let mut unclaimed = saved.clone();
    let blocks = elements
        .iter()
        .map(|(kind, text)| SceneBlockDraft {
            block_id: unclaimed
                .iter()
                .position(|block| block.block.text == *text)
                .map(|index| unclaimed.remove(index).block.id),
            block_kind: kind.clone(),
            text: (*text).into(),
        })
        .collect();
    crate::script_scene_service::revise_scene(
        &world.state,
        CommandEnvelope::new(ReviseSceneCommand {
            document_id: ScriptDocumentId::new("script.document.main").unwrap(),
            source_node_id: world.scenes[0],
            expected_blocks: saved
                .iter()
                .map(|block| SceneBlockRef {
                    block_id: block.block.id.clone(),
                    revision_event_id: block.revision_event_id.unwrap(),
                })
                .collect(),
            blocks,
        }),
    )
    .await
    .unwrap();
}

/// The loop the app is for: jot a line, let the AI write the rest, change one
/// of its lines on the page, and have the rest written again.
#[tokio::test]
async fn a_jotted_line_and_an_edited_ai_line_survive_the_page_and_the_next_draft() {
    use ScriptBlockKind::{Action, Character, Dialogue, SceneHeading};
    const HEADING: &str = "INT. OLD PIER - NIGHT";
    const JOTTED: &str = "Mara drops the key in the water.";
    let mut world = harbour(&[""]).await;
    save_page(&world, &[(SceneHeading, HEADING), (Action, JOTTED)]).await;

    let model = Model::serve(
        &world,
        [],
        &[&gaps(&[
            "",
            "The lamp gutters.\n\nJONAS\nYou came back.",
            "It sinks.",
        ])],
    );
    world.generate(1).await.unwrap();
    assert_eq!(writers_words(&world), [HEADING, JOTTED]);

    save_page(
        &world,
        &[
            (SceneHeading, HEADING),
            (Action, "The lamp gutters."),
            (Character, "JONAS"),
            (Dialogue, "You came back late."),
            (Action, JOTTED),
            (Action, "It sinks."),
        ],
    )
    .await;
    let kept = [HEADING, "You came back late.", JOTTED];
    assert_eq!(writers_words(&world), kept);

    model.add(
        [],
        &[&gaps(&["", "Rain.\n\nJONAS", "Jonas dives.", "Bubbles."])],
    );
    world.generate(1).await.unwrap();
    assert_eq!(writers_words(&world), kept);
    let text = world.text(1);
    let at = |words: &str| {
        text.find(words)
            .unwrap_or_else(|| panic!("{words}\n{text}"))
    };
    let order = [
        HEADING,
        "Rain.",
        kept[1],
        "Jonas dives.",
        JOTTED,
        "Bubbles.",
    ]
    .map(at);
    assert!(order.is_sorted(), "{text}");
    assert!(!text.contains("gutters") && !text.contains("It sinks"));
    let kinds: Vec<_> = world
        .blocks(1)
        .into_iter()
        .filter(|block| kept.contains(&block.block.text.as_str()))
        .map(|block| block.block.block_kind)
        .collect();
    assert_eq!(kinds, [SceneHeading, Dialogue, Action]);
}
