//! Only plain statements against facts that a scene cannot move on from.
use super::*;
use crate::story_memory::contradictions::raise;
use crate::story_memory::{facts, statement};

fn questions(story: &Story) -> Vec<String> {
    facts::questions(&story.conn)
        .unwrap()
        .iter()
        .map(statement)
        .collect()
}

fn asked(notes: &str) -> Vec<String> {
    let mut story = Story::new(6);
    story.add_entry("tower", "location", "Water Tower");
    story.set(Ai, draft("teo", Kind::Life, "dead", 1));
    let mut held = holds("mara", "key", 1);
    held.until_scene = Some(node(5));
    story.set(Writer, held);
    let mut waits = StoryFactDraft::new(entry("mara"), Kind::Location, "");
    (waits.value, waits.object) = (None, Some(entry("pier")));
    (waits.from_scene, waits.until_scene) = (Some(node(1)), Some(node(5)));
    story.set(Writer, waits);
    story.notes(3, notes);
    raise(&mut story.conn, node(3), 1).unwrap();
    // The same words again ask nothing new.
    assert_eq!(raise(&mut story.conn, node(3), 1).unwrap(), 0);
    questions(&story)
}

#[test]
fn plain_statements_against_lasting_facts_are_questions() {
    assert_eq!(asked("Teo is alive and well."), ["Teo Lind is alive"]);
    assert_eq!(asked("Rain. Teo is not dead!"), ["Teo Lind is alive"]);
    assert_eq!(
        asked("Mara is at the Water Tower."),
        ["Mara Voss is at Water Tower"]
    );
    assert_eq!(
        asked("Teo has the brass key."),
        ["Teo Lind holds brass key"]
    );
}

#[test]
fn anything_less_plain_is_left_alone() {
    for notes in [
        "Teo is dead.",
        "Is Teo alive?",
        "\"Teo is alive\", she says.",
        "MARA\nTeo is alive.",
        "Mara dreams that Teo is alive.",
        "If Teo is alive, Mara leaves.",
        "Mara is at the pier.",
        "Mara has the brass key.",
        "Teo is alive to her.",
        "Teo has a brass key ring.",
    ] {
        assert_eq!(asked(notes), Vec::<String>::new(), "{notes}");
    }
}

#[test]
fn a_fact_without_an_end_may_be_moved_on_from() {
    let mut story = Story::new(3);
    story.set(Writer, holds("mara", "key", 1));
    story.notes(2, "Teo has the brass key.");
    assert_eq!(raise(&mut story.conn, node(2), 1).unwrap(), 0);
}
