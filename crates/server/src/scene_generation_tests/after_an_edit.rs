//! Written scenes that no longer fit after the writer changes something.
use eidetic_core::contracts::*;
use serde_json::json;

use super::model::{Model, done, settles};
use super::story::{fact, harbour};
use super::world::{World, entry};
use super::writers_text::save_page;
use crate::story_memory::service;

fn impact(world: &World, scene: usize) -> ScriptImpactProjection {
    let conn = crate::sqlite::open_write_connection(&world.path).unwrap();
    let segment = crate::script_scene_layout::segment_id(world.scenes[scene - 1]);
    crate::script_impact_projection::load_impact(&conn, &segment)
        .unwrap()
        .expect("the AI wrote it")
}

fn changes(world: &World, scene: usize) -> Vec<(Option<String>, Option<String>)> {
    impact(world, scene)
        .story
        .into_iter()
        .map(|cause| (cause.was, cause.now))
        .collect()
}

fn told(was: Option<&str>, now: Option<&str>) -> (Option<String>, Option<String>) {
    (was.map(Into::into), now.map(Into::into))
}

async fn change(world: &World, statement: &StoryStatement, value: &str) -> Result<(), String> {
    let command = CommandEnvelope::new(ChangeStoryFactCommand {
        fact: statement.fact,
        expected_event_id: statement.event_id,
        value: value.into(),
    });
    service::change_fact(&world.state, command)
        .await
        .map_err(|error| error.message().to_owned())
}

async fn statements(world: &World, scene: usize) -> Vec<StoryStatement> {
    service::scene_statements(&world.state, world.scenes[scene - 1])
        .await
        .unwrap()
        .statements
}

/// S1 gives Mara the key, S2 is written from that, S3 names neither.
async fn three_scenes() -> (World, Model) {
    let mut world = harbour(&["Mara finds the Brass Key.", "Mara waits.", "Rain."]).await;
    let model = Model::serve(
        &world,
        [
            settles("S1", json!([fact("Mara", "holds", "Brass Key")])),
            done(),
        ],
        &["Mara pockets a key.", "Mara turns the key.", "Rain falls."],
    );
    for scene in 1..=3 {
        world.generate(scene).await.unwrap();
        assert!(!impact(&world, scene).needs_review, "{scene}");
    }
    (world, model)
}

#[tokio::test]
async fn a_correction_marks_the_scene_that_said_it_and_those_written_from_it() {
    let (mut world, _model) = three_scenes().await;
    let [key] = <[_; 1]>::try_from(statements(&world, 1).await).unwrap();
    assert_eq!(key.says, "Mara Voss holds Brass Key");
    assert_eq!(key.origin, StoryStatementOrigin::Ai);
    assert_eq!(key.edit.about, "Brass Key");
    assert_eq!(key.edit.choices, ["Jonas Lind", "Mara Voss", "No one"]);
    let touched = service::touched_scenes(&world.state, key.fact)
        .await
        .unwrap();
    let touched: Vec<_> = touched.iter().map(|item| &*item.scene.title).collect();
    assert_eq!(touched, ["Scene 2"]);

    assert_eq!(
        change(&world, &key, "The Moon").await.unwrap_err(),
        "The Moon is not a character in the bible."
    );
    change(&world, &key, "Jonas Lind").await.unwrap();
    let was = told(
        Some("Mara Voss holds Brass Key"),
        Some("Jonas Lind holds Brass Key"),
    );
    assert_eq!(changes(&world, 1), std::slice::from_ref(&was));
    assert_eq!(changes(&world, 2), [was]);
    assert!(!impact(&world, 3).needs_review);
    // What was on screen is out of date now.
    assert!(change(&world, &key, "No one").await.is_err());
    let now = &statements(&world, 1).await[0];
    assert_eq!(now.origin, StoryStatementOrigin::Writer);

    // Writing it again settles it, from the new value.
    world.generate(2).await.unwrap();
    assert!(!impact(&world, 2).needs_review);
}

#[tokio::test]
async fn a_kept_scene_is_left_alone_until_something_else_changes() {
    let (world, _model) = three_scenes().await;
    let key = statements(&world, 1).await.remove(0);
    change(&world, &key, "Jonas Lind").await.unwrap();
    let keep = |world: &World| {
        let impact = impact(world, 2);
        CommandEnvelope::new(KeepWrittenSceneCommand {
            segment_id: crate::script_scene_layout::segment_id(world.scenes[1]),
            generation_event_id: impact.generation_event_id,
            seen: impact.review_keys,
        })
    };
    let old = keep(&world);
    crate::script_scene_keep::keep_written_scene(&world.state, old.clone())
        .await
        .unwrap();
    // The same request twice does no harm.
    crate::script_scene_keep::keep_written_scene(&world.state, old)
        .await
        .unwrap();
    let kept = impact(&world, 2);
    assert!(!kept.needs_review && kept.story.is_empty());
    assert!(impact(&world, 1).needs_review);

    let key = statements(&world, 1).await.remove(0);
    change(&world, &key, "No one").await.unwrap();
    let now = told(
        Some("Mara Voss holds Brass Key"),
        Some("Jonas Lind does not hold Brass Key"),
    );
    assert_eq!(changes(&world, 2), [now]);
    let mut stale = keep(&world);
    stale.payload.generation_event_id = impact(&world, 1).generation_event_id;
    let refused = crate::script_scene_keep::keep_written_scene(&world.state, stale).await;
    assert!(matches!(
        refused,
        Err(crate::backend_error::BackendError::Conflict(_))
    ));
}

#[tokio::test]
async fn a_removed_fact_and_a_new_one_about_someone_in_the_scene_both_count() {
    let (world, _model) = three_scenes().await;
    let key = statements(&world, 1).await.remove(0);
    let retire = CommandEnvelope::new(RetireStoryFactCommand {
        fact: key.fact,
        expected_event_id: key.event_id,
    });
    service::retire_fact(&world.state, retire).await.unwrap();
    let gone = told(Some("Mara Voss holds Brass Key"), None);
    assert_eq!(changes(&world, 1), std::slice::from_ref(&gone));
    assert_eq!(changes(&world, 2), std::slice::from_ref(&gone));

    let mut hurt = world.fact("mara", StoryFactKind::Health, "broken wrist", 0);
    hurt.stated_scene = None;
    world.record(StoryFactSource::Writer, hurt).await;
    let hurt = told(None, Some("Mara Voss: broken wrist"));
    assert_eq!(changes(&world, 2), [gone, hurt]);
    assert!(!impact(&world, 3).needs_review);
}

#[tokio::test]
async fn an_accepted_question_marks_the_scene_that_was_told_to_leave_it_out() {
    let mut world = harbour(&["Mara waits."]).await;
    world
        .record(
            StoryFactSource::Writer,
            world.fact("mara", StoryFactKind::Life, "alive", 0),
        )
        .await;
    let _model = Model::serve(
        &world,
        [settles("S1", json!([fact("Mara", "life", "dead")])), done()],
        &["Mara waits."],
    );
    world.generate(1).await.unwrap();
    let list = service::question_list(&world.state).await.unwrap();
    let [question] = list.questions.as_slice() else {
        panic!("{list:?}");
    };
    assert_eq!(question.wants.says, "Mara Voss is dead");
    assert_eq!(question.wants.scene.as_ref().unwrap().title, "Scene 1");
    let established = question.established.as_ref().unwrap();
    assert_eq!(
        (&*established.says, &established.origin, &established.scene),
        ("Mara Voss is alive", &StoryStatementOrigin::Writer, &None)
    );
    assert!(question.still_established);
    let answer = |accept, against| {
        CommandEnvelope::new(AnswerStoryQuestionCommand {
            fact: question.wants.fact,
            expected_event_id: question.wants.event_id,
            accept,
            expected_against_event_id: Some(against),
        })
    };
    // The other side of the question is not what the writer read.
    let stale = service::answer_question(&world.state, answer(true, question.wants.event_id));
    assert!(matches!(
        stale.await,
        Err(crate::backend_error::BackendError::Conflict(_))
    ));
    service::answer_question(&world.state, answer(true, established.event_id))
        .await
        .unwrap();
    assert_eq!(changes(&world, 1), [told(None, Some("Mara Voss is dead"))]);
    let list = service::question_list(&world.state).await.unwrap();
    assert!(list.questions.is_empty());
}

#[tokio::test]
async fn a_question_from_the_writers_words_goes_when_the_words_do() {
    let mut world = harbour(&["Mara waits.", "Mara is dead."]).await;
    world
        .record(
            StoryFactSource::Writer,
            world.fact("mara", StoryFactKind::Life, "alive", 0),
        )
        .await;
    let model = Model::serve(&world, [], &["Jonas waits."]);
    world.generate(2).await.unwrap();
    let list = service::question_list(&world.state).await.unwrap();
    assert_eq!(list.questions[0].wants.origin, StoryStatementOrigin::Note);
    let conn = crate::sqlite::open_write_connection(&world.path).unwrap();
    conn.execute(
        "UPDATE nodes SET content_json = json_set(content_json, '$.notes', 'Mara sleeps.')
         WHERE name = 'Scene 2'",
        [],
    )
    .unwrap();
    let list = service::question_list(&world.state).await.unwrap();
    assert!(list.questions.is_empty());
    model.add([], &["Mara sleeps."]);
    world.generate(2).await.unwrap();
    assert_eq!(world.facts()[1], "retired imported Mara Voss is dead");
    // The same line written again is a new disagreement.
    world
        .line(2, ScriptBlockKind::Action, "Mara is dead.")
        .await;
    model.add([], &["[GAP 1]\nRain.\n[/GAP 1]\n[GAP 2]\n\n[/GAP 2]\n"]);
    world.generate(2).await.unwrap();
    let list = service::question_list(&world.state).await.unwrap();
    assert_eq!(
        list.questions[0].wants.origin,
        StoryStatementOrigin::Line {
            text: "Mara is dead.".into()
        }
    );
}

#[tokio::test]
async fn turning_the_ai_down_does_not_settle_the_writers_own_words() {
    let mut world = harbour(&["Mara waits.", "Mara is dead."]).await;
    world
        .record(
            StoryFactSource::Writer,
            world.fact("mara", StoryFactKind::Life, "alive", 0),
        )
        .await;
    let model = Model::serve(
        &world,
        [settles("S1", json!([fact("Mara", "life", "dead")])), done()],
        &["Mara waits.", "Jonas waits.", "Jonas sleeps."],
    );
    world.generate(1).await.unwrap();
    model.add([done()], &[]);
    // One question at a time about the same thing.
    world.generate(2).await.unwrap();
    for origin in [StoryStatementOrigin::Ai, StoryStatementOrigin::Note] {
        let list = service::question_list(&world.state).await.unwrap();
        let [question] = list.questions.as_slice() else {
            panic!("{list:?}");
        };
        assert_eq!(question.wants.origin, origin);
        let keep = AnswerStoryQuestionCommand {
            fact: question.wants.fact,
            expected_event_id: question.wants.event_id,
            accept: false,
            expected_against_event_id: None,
        };
        service::answer_question(&world.state, CommandEnvelope::new(keep))
            .await
            .unwrap();
        model.add([done()], &["Jonas waits again."]);
        world.generate(2).await.unwrap();
    }
    let list = service::question_list(&world.state).await.unwrap();
    assert!(list.questions.is_empty(), "{list:?}");
}

#[tokio::test]
async fn something_else_answers_a_question_and_the_same_as_before_keeps_it() {
    for (value, now) in [("Lisbon", "Mara Voss is at Lisbon"), ("Old Pier", "")] {
        let mut world = harbour(&["Mara waits."]).await;
        let mut there = world.fact("mara", StoryFactKind::Location, "", 1);
        there.value = None;
        there.object = Some(entry("pier"));
        world.record(StoryFactSource::Writer, there).await;
        let _model = Model::serve(
            &world,
            [
                settles("S1", json!([fact("Mara", "location", "Paris")])),
                done(),
            ],
            &["Mara waits."],
        );
        world.generate(1).await.unwrap();
        let list = service::question_list(&world.state).await.unwrap();
        change(&world, &list.questions[0].wants, value)
            .await
            .unwrap();
        let list = service::question_list(&world.state).await.unwrap();
        assert!(list.questions.is_empty(), "{list:?}");
        let current: Vec<String> = world
            .facts()
            .into_iter()
            .filter(|fact| fact.starts_with("current"))
            .collect();
        let mut expected = vec!["current writer Mara Voss is at Old Pier".to_owned()];
        if !now.is_empty() {
            expected.push(format!("current writer {now}"));
        }
        assert_eq!(current, expected);
        let marked = impact(&world, 1).needs_review;
        assert_eq!(marked, !now.is_empty());
    }
}

#[tokio::test]
async fn an_edit_that_was_undone_on_the_page_leaves_later_scenes_alone() {
    use ScriptBlockKind::{Action, SceneHeading};
    let mut world = harbour(&["Mara waits.", "Mara leaves."]).await;
    let _model = Model::serve(
        &world,
        [],
        &["INT. PIER - NIGHT\n\nMara waits.", "Mara leaves."],
    );
    world.generate(1).await.unwrap();
    world.generate(2).await.unwrap();
    // The page saves the elements of an AI passage as blocks of their own.
    let heading = (SceneHeading, "INT. PIER - NIGHT");
    save_page(&world, &[heading.clone(), (Action, "Mara waits. Alone.")]).await;
    assert!(impact(&world, 2).needs_review);
    save_page(&world, &[heading.clone(), (Action, "Mara waits.\n")]).await;
    assert!(!impact(&world, 2).needs_review);
    save_page(&world, &[heading]).await;
    assert!(impact(&world, 2).needs_review);
}
