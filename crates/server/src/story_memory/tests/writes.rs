use super::super::record::{ReadClock, answer_question, record_facts, retire_fact, revise_fact};
use super::*;

#[test]
fn an_ai_fact_never_overrides_a_writers_and_becomes_a_question() {
    let mut story = Story::new(4);
    let mut there = draft("mara", Kind::Location, "the harbour", 1);
    there.until_scene = Some(node(4));
    let writers = story.set(Writer, there);
    let outcome = story.record(Ai, draft("mara", Kind::Location, "Paris", 2));
    let FactOutcome::AskedWriter { fact, against } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(against.number, writers);
    assert_eq!(story.true_at(4, "mara"), ["Mara Voss is at the harbour"]);

    let answer = |accept| {
        CommandEnvelope::new(AnswerStoryQuestionCommand {
            fact: fact.number,
            expected_event_id: fact.event_id,
            accept,
            expected_against_event_id: None,
        })
    };
    let accept = answer(true);
    assert_eq!(
        answer_question(&mut story.conn, &accept, 2).unwrap(),
        RecordChangeOutcome::Recorded
    );
    assert_eq!(
        answer_question(&mut story.conn, &accept, 2).unwrap(),
        RecordChangeOutcome::AlreadyRecorded
    );
    assert_eq!(story.true_at(2, "mara"), ["Mara Voss is at the harbour"]);
    assert_eq!(story.true_at(4, "mara"), ["Mara Voss is at Paris"]);
    assert_eq!(story.by_number(fact.number).source, Writer);
    // A second answer from an old screen is refused.
    assert!(answer_question(&mut story.conn, &answer(false), 2).is_err());
}

#[test]
fn the_ai_may_move_someone_on_in_a_later_scene_but_not_in_the_writers_own() {
    let mut story = Story::new(8);
    story.set(Writer, draft("mara", Kind::Location, "the harbour", 2));
    assert!(matches!(
        story.record(Ai, draft("mara", Kind::Location, "Paris", 2)),
        FactOutcome::AskedWriter { .. }
    ));
    story.set(Ai, draft("mara", Kind::Location, "Oslo", 4));
    assert_eq!(story.true_at(4, "mara"), ["Mara Voss is at the harbour"]);
    assert_eq!(story.true_at(5, "mara"), ["Mara Voss is at Oslo"]);
    // The writer's next word on it wins from there on.
    story.set(Writer, draft("mara", Kind::Location, "the harbour", 6));
    assert_eq!(story.true_at(6, "mara"), ["Mara Voss is at Oslo"]);
    assert_eq!(story.true_at(7, "mara"), ["Mara Voss is at the harbour"]);
}

#[test]
fn the_ai_must_ask_before_changing_what_does_not_simply_move_on() {
    for (kind, writers, ais) in [
        (Kind::Life, "alive", "dead"),
        (Kind::Health, "lost her left hand", "has a fever"),
        (Kind::Condition, "a night porter", "unemployed"),
    ] {
        let mut story = Story::new(6);
        story.set(Writer, draft("mara", kind, writers, 1));
        let before = story.true_at(5, "mara");
        assert!(matches!(
            story.record(Ai, draft("mara", kind, ais, 4)),
            FactOutcome::AskedWriter { .. }
        ));
        assert_eq!(story.true_at(5, "mara"), before);
    }
}

#[test]
fn a_writers_later_fact_beats_an_earlier_ai_fact_and_the_ai_one_shows_before_it() {
    let mut story = Story::new(6);
    story.set(Ai, draft("teo", Kind::Condition, "unemployed", 1));
    story.set(Writer, draft("teo", Kind::Condition, "a night porter", 3));
    assert_eq!(story.true_at(2, "teo"), ["Teo Lind, condition: unemployed"]);
    assert_eq!(
        story.true_at(5, "teo"),
        ["Teo Lind, condition: a night porter"]
    );
}

#[test]
fn a_writers_fact_that_stopped_leaves_room_for_the_ai() {
    let mut story = Story::new(6);
    let mut tied = draft("teo", Kind::Restraint, "tied to a chair", 1);
    tied.until_scene = Some(node(3));
    story.set(Writer, tied);
    assert!(matches!(
        story.record(Ai, draft("teo", Kind::Restraint, "handcuffed", 2)),
        FactOutcome::AskedWriter { .. }
    ));
    story.set(Ai, draft("teo", Kind::Restraint, "locked in a van", 4));
    assert_eq!(
        story.true_at(3, "teo"),
        ["Teo Lind, restraint: tied to a chair"]
    );
    assert_eq!(
        story.true_at(5, "teo"),
        ["Teo Lind, restraint: locked in a van"]
    );
}

#[test]
fn what_the_ai_invents_reaches_every_other_scene_at_once() {
    let mut story = Story::new(5);
    let mut sister = draft("teo", Kind::Trait, "has a sister called Ines", 3);
    let later_only = story.set(Ai, sister.clone());
    assert_eq!(
        story.true_at(5, "teo"),
        ["Teo Lind, trait: has a sister called Ines"]
    );
    assert_eq!(story.later_than(1, "teo"), [later_only]);
    sister.from_scene = None;
    sister.value = Some("is colour-blind".into());
    let always = story.set(Ai, sister);
    assert_eq!(story.facts_at(1, "teo")[0].number, always);
    assert_eq!(story.facts_at(1, "teo")[0].source, Ai);
    // The writer replaces it without being asked anything.
    let fact = story.by_number(always);
    let command = CommandEnvelope::new(ReviseStoryFactCommand {
        fact: always,
        expected_event_id: fact.event_id,
        replacement: draft("teo", Kind::Trait, "sees perfectly well", 0),
    });
    let (_, outcome) = revise_fact(&mut story.conn, &command, 2).unwrap();
    assert!(matches!(outcome, FactOutcome::Saved { .. }));
    assert_eq!(
        story.true_at(1, "teo"),
        ["Teo Lind, trait: sees perfectly well"]
    );
    // Sent again it changes nothing; sent from an old screen it is refused.
    let events = story.events();
    revise_fact(&mut story.conn, &command, 2).unwrap();
    assert_eq!(story.events(), events);
    let stale = CommandEnvelope::new(command.payload);
    assert!(revise_fact(&mut story.conn, &stale, 3).is_err());
}

#[test]
fn two_writer_values_for_one_moment_become_a_question() {
    let mut story = Story::new(4);
    story.set(Writer, draft("mara", Kind::Life, "alive", 2));
    assert!(matches!(
        story.record(Writer, draft("mara", Kind::Life, "dead", 2)),
        FactOutcome::AskedWriter { .. }
    ));
    // Given an order, both are meant.
    let mut dies = draft("mara", Kind::Life, "dead", 2);
    dies.from_order = Some(5);
    story.set(Writer, dies);
    assert_eq!(story.true_at(3, "mara"), ["Mara Voss is dead"]);
}

#[test]
fn the_same_command_is_saved_once_and_restating_a_fact_leaves_no_history() {
    let mut story = Story::new(3);
    let command = CommandEnvelope::new(RecordStoryFactsCommand {
        source: Ai,
        facts: vec![
            draft("mara", Kind::Goal, "find her brother", 1),
            draft("teo", Kind::Life, "alive", 0),
        ],
        origin: None,
    });
    record_facts(&mut story.conn, &command, None, 1).unwrap();
    let events = story.events();
    let (outcome, again) = record_facts(&mut story.conn, &command, None, 1).unwrap();
    assert_eq!(outcome, RecordChangeOutcome::AlreadyRecorded);
    assert!(
        again
            .iter()
            .all(|o| matches!(o, FactOutcome::AlreadyKnown { .. }))
    );

    let restated = story.record(Ai, draft("mara", Kind::Goal, "Find her brother.", 2));
    assert!(matches!(restated, FactOutcome::AlreadyKnown { .. }));
    assert_eq!(story.events(), events);
    let facts: u32 = story
        .conn
        .query_row("SELECT count(*) FROM story_facts", [], |row| row.get(0))
        .unwrap();
    assert_eq!(facts, 2);
}

#[test]
fn an_agent_with_an_old_read_is_told_what_changed() {
    let mut story = Story::new(4);
    story.set(Ai, draft("mara", Kind::Location, "the stairs", 1));
    let clock = ReadClock {
        default: ReadClock::now(&story.conn).unwrap(),
        ..ReadClock::default()
    };
    // Someone else moves her after the agent read the scene.
    story.set(Ai, draft("mara", Kind::Location, "the roof", 2));
    let command = CommandEnvelope::new(RecordStoryFactsCommand {
        source: Ai,
        facts: vec![draft("mara", Kind::Location, "the attic", 3)],
        origin: None,
    });
    // A run is known by its id; two anonymous writers count as the same one.
    story
        .conn
        .execute("UPDATE story_facts SET run_id = 'other'", [])
        .unwrap();
    let (_, outcomes) = record_facts(&mut story.conn, &command, Some(&clock), 1).unwrap();
    let [FactOutcome::Refused { reason }] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert!(
        reason.contains("the roof") && reason.contains("look_up"),
        "{reason}"
    );
}

#[test]
fn passing_moods_and_shapeless_facts_are_refused() {
    let mut story = Story::new(3);
    let refused = [
        draft("mara", Kind::Condition, "very nervous and tired", 1),
        draft("mara", Kind::Health, "exhausted", 1),
        draft("mara", Kind::Life, "barely alive", 1),
        draft("mara", Kind::Trait, "  ", 1),
        draft("mara", Kind::Trait, &"x".repeat(201), 1),
    ];
    for draft in refused {
        let outcome = story.record(Ai, draft.clone());
        assert!(matches!(outcome, FactOutcome::Refused { .. }), "{draft:?}");
    }
    let mut backwards = draft("mara", Kind::Health, "broken wrist", 3);
    backwards.until_scene = Some(node(1));
    assert!(matches!(
        story.record(Writer, backwards),
        FactOutcome::Refused { .. }
    ));
    story.set(
        Ai,
        draft("mara", Kind::Condition, "wanted by the police", 1),
    );
    story.set(Writer, draft("teo", Kind::Condition, "nervous", 1));
}

#[test]
fn a_saved_fact_says_what_it_replaced_and_what_a_later_scene_settles() {
    let mut story = Story::new(6);
    story.set(Ai, draft("mara", Kind::Location, "the harbour", 1));
    story.set(Writer, draft("mara", Kind::Location, "the cellar", 5));
    let FactOutcome::Saved {
        replaces, later, ..
    } = story.record(Ai, draft("mara", Kind::Location, "the roof", 2))
    else {
        panic!();
    };
    assert_eq!(replaces.unwrap().value.unwrap(), "the harbour");
    assert_eq!(later.unwrap().value.unwrap(), "the cellar");
}

#[test]
fn a_retired_fact_is_gone_and_its_history_stays() {
    let mut story = Story::new(3);
    let number = story.set(Writer, draft("mara", Kind::Trait, "never lies", 0));
    let fact = story.by_number(number);
    let command = CommandEnvelope::new(RetireStoryFactCommand {
        fact: number,
        expected_event_id: fact.event_id,
    });
    retire_fact(&mut story.conn, &command, 2).unwrap();
    assert!(story.true_at(2, "mara").is_empty());
    let revisions: u32 = story
        .conn
        .query_row(
            "SELECT count(*) FROM object_revisions WHERE object_id = ?1",
            [&fact.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(revisions, 2);
}

#[test]
fn affected_scenes_stop_where_the_value_agrees_again() {
    let mut story = Story::new(6);
    for scene in 1..=6 {
        story.script(scene, &[("action", "Mara waits by the door.", false)]);
    }
    // S5 never names her and was not written from a fact about her.
    story
        .conn
        .execute(
            "UPDATE script_blocks SET text = 'Rain.' WHERE id = 'block.5.0'",
            [],
        )
        .unwrap();
    story.set(Writer, draft("mara", Kind::Location, "the harbour", 0));
    story.set(Writer, draft("mara", Kind::Location, "the harbour", 5));
    let moved = story.set(Writer, draft("mara", Kind::Location, "Oslo", 2));
    let scenes = |story: &Story| -> Vec<u32> {
        story.memory(|m| {
            m.affected(&m.fact(&format!("F{moved}")).unwrap())
                .unwrap()
                .iter()
                .map(|item| item.scene_number)
                .collect()
        })
    };
    assert_eq!(scenes(&story), [3, 4]);
    let receipt = CommandEnvelope::new(RecordSceneReceiptCommand {
        scene: node(5),
        given: vec![moved],
    });
    scenes::record_receipt(&mut story.conn, &receipt, 2).unwrap();
    assert_eq!(scenes(&story), [3, 4, 5]);
    let text = story
        .memory(|m| m.scenes_affected(&format!("F{moved}")))
        .unwrap()
        .text;
    assert!(
        text.contains("S3 Scene 3 (names Mara Voss): was Mara Voss is at the harbour; now Mara Voss is at Oslo"),
        "{text}"
    );
}
