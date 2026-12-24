use super::*;
use crate::state::{AppState, ServerEvent};
use crate::story_memory::service;

#[tokio::test]
async fn the_app_sees_what_waits_for_the_writer_and_hears_of_changes() {
    let mut story = Story::new(4);
    let mut waits = draft("mara", Kind::Location, "Old Pier", 1);
    waits.until_scene = Some(node(4));
    let place = story.set(Writer, waits);
    let lost = story.set(Writer, draft("teo", Kind::Health, "broken wrist", 2));
    story
        .place(3, Some(StoryPlacement::Before { scene: node(2) }))
        .unwrap();
    story.delete_scene(2);
    let state = AppState::new().await;
    *state.project.lock() = Some(eidetic_core::Template::MultiCam.build_project("Facts"));
    state.project_database.set_active_path(story.path.clone());
    let mut events = state.events_tx.subscribe();

    let command = CommandEnvelope::new(RecordStoryFactsCommand {
        source: Ai,
        facts: vec![draft("mara", Kind::Location, "Lisbon", 3)],
        origin: None,
    });
    service::record_facts(&state, command.clone())
        .await
        .unwrap();
    assert!(matches!(events.try_recv(), Ok(ServerEvent::BibleChanged)));
    // Sent twice, it is saved and announced once.
    service::record_facts(&state, command).await.unwrap();
    assert!(events.try_recv().is_err());

    let attention = service::attention(&state).await.unwrap();
    let [(question, against)] = attention.questions.as_slice() else {
        panic!("{:?}", attention.questions);
    };
    assert_eq!(against.as_ref().unwrap().number, place);
    assert_eq!(attention.without_a_start[0].number, lost);
    assert_eq!(attention.displaced[0].number, 3);

    let answer = CommandEnvelope::new(AnswerStoryQuestionCommand {
        fact: question.number,
        expected_event_id: question.event_id,
        accept: true,
        expected_against_event_id: None,
    });
    service::answer_question(&state, answer).await.unwrap();
    let facts = service::scene_facts(&state, node(3)).await.unwrap();
    assert_eq!(
        (facts[0].number, facts[0].source),
        (question.number, Writer)
    );
    let brief = service::scene_brief(&state, node(4)).await.unwrap();
    assert_eq!(
        brief.estimated_tokens,
        brief.text.chars().count().div_ceil(4)
    );
    let order = service::story_order(&state).await.unwrap();
    assert_eq!(
        order.iter().map(|scene| scene.number).collect::<Vec<_>>(),
        [1, 3, 4]
    );
}
