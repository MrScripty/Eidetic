use super::super::brief::BRIEF_CHARS;
use super::*;

fn brief(story: &Story, scene: &str) -> super::super::read::Answer {
    story.memory(|m| m.scene_brief(scene)).unwrap()
}

/// The lines under a heading that starts with `heading`.
fn section<'a>(text: &'a str, heading: &str) -> Vec<&'a str> {
    text.split("\n\n")
        .find(|part| part.starts_with(heading))
        .map(|part| part.lines().skip(1).collect())
        .unwrap_or_default()
}

#[test]
fn a_brief_keeps_now_later_and_undecided_apart() {
    let mut story = Story::new(6);
    story.notes(3, "Mara finds Teo in the Cellar. She must not forgive him.");
    story.notes(2, "The storm arrives.");
    story.script(
        3,
        &[
            ("character", "MARA", true),
            ("dialogue", "You kept it. All this time.", true),
            ("action", "Teo says nothing.", false),
        ],
    );
    let mut waits = draft("mara", Kind::Location, "Old Pier", 1);
    waits.until_scene = Some(node(6));
    let place = story.set(Writer, waits);
    let sister = story.set(Ai, draft("teo", Kind::Trait, "has a sister called Ines", 1));
    let knows = story.set(Writer, draft("mara", Kind::Knows, "Teo sold the boat", 2));
    let sets = story.set(Writer, holds("mara", "key", 3));
    let scar = story.set(
        Writer,
        draft("teo", Kind::Appearance, "burned right hand", 5),
    );
    let unrelated = story.set(Writer, draft("pier", Kind::Condition, "demolished", 6));
    story.record(Ai, draft("mara", Kind::Location, "Lisbon", 2));

    let answer = brief(&story, "S3");
    let text = &answer.text;
    assert!(text.starts_with(
        "S3 Scene 3\nHappens 3 of 6 in story order, assumed from where it is shown.\nWhere: Cellar\n"
    ));
    assert_eq!(answer.given, [place, sister, knows]);
    let now = section(text, "True as this scene begins:");
    assert!(
        now.contains(&"F2 Teo Lind, trait: has a sister called Ines (since S1, AI)"),
        "{text}"
    );
    assert_eq!(section(text, "This scene must set").len(), 1);
    assert!(section(text, "This scene must set")[0].starts_with(&format!("F{sets} ")));
    let later = section(text, "Settled later, not true yet in S3");
    assert_eq!(
        later,
        [format!(
            "F{scar} Teo Lind, appearance: burned right hand (since S5, writer)"
        )]
    );
    assert!(!text.contains(&format!("F{unrelated} ")));
    assert_eq!(
        section(text, "Waiting for the writer"),
        [format!("Mara Voss is at Lisbon - disagrees with F{place}")]
    );
    assert_eq!(
        section(text, "The writer's own lines"),
        ["line 1 MARA", "line 2 MARA: You kept it. All this time."]
    );
    assert_eq!(
        section(text, "Scenes either side"),
        [
            "Before: S2 Scene 2: The storm arrives.",
            "Next, not happened yet: S4 Scene 4"
        ]
    );
}

#[test]
fn a_flashback_brief_says_where_it_belongs_and_leaks_nothing() {
    let mut story = Story::new(4);
    story.notes(4, "Mara and Teo, years ago.");
    story.set(Writer, draft("teo", Kind::Life, "dead", 2));
    story.place(4, Some(StoryPlacement::BeforeStory)).unwrap();
    let text = brief(&story, "S4").text;
    assert!(
        text.contains("Happens 1 of 4 in story order, placed by the writer. Shown 4 of 4 on screen, after S3 Scene 3, which happens later."),
        "{text}"
    );
    assert!(section(&text, "True as this scene begins:").is_empty());
    assert_eq!(
        section(&text, "Settled later"),
        ["F1 Teo Lind is dead (since S2, writer)"]
    );
}

#[test]
fn a_crowded_brief_stays_in_its_limit_and_says_what_it_left_out() {
    let mut story = Story::new(4);
    story.notes(3, &"Mara and Teo argue about the brass key. ".repeat(40));
    for index in 0..60 {
        let subject = if index % 2 == 0 { "mara" } else { "teo" };
        let kind = [Kind::Trait, Kind::Knows, Kind::Goal][index % 3];
        let value = format!("detail {index} {}", "that takes up room ".repeat(8));
        story.set(Writer, draft(subject, kind, &value, 1));
    }
    let answer = brief(&story, "S3");
    let size = answer.text.chars().count();
    assert!(size <= BRIEF_CHARS, "{size}");
    assert!(
        answer
            .text
            .contains("more. Call look_up with a name to see them.")
    );
    for number in &answer.given {
        assert!(answer.text.contains(&format!("F{number} ")));
    }
}

#[test]
fn an_empty_scene_still_gets_a_brief() {
    let story = Story::new(1);
    let text = brief(&story, "S1").text;
    assert_eq!(
        text,
        "S1 Scene 1\nHappens 1 of 1 in story order, assumed from where it is shown.\nNo bible entry is named in this scene yet, so no facts are listed."
    );
}

#[test]
fn the_bible_baseline_is_shown_even_when_a_timed_value_exists() {
    let story = Story::new(2);
    story.notes(1, "Mara alone.");
    story.field("mara", "occupation", "harbour pilot");
    story
        .conn
        .execute(
            "INSERT INTO bible_graph_snapshots (id, node_id, at_ms, label, sort_order, created_event_id, updated_event_id)
             VALUES ('s', 'mara', 5, 'later', 0, ?1, ?1)",
            [&story.event],
        )
        .unwrap();
    story
        .conn
        .execute(
            "INSERT INTO bible_graph_snapshot_fields (id, snapshot_id, part_key, part_name, field_key, text_value, sort_order, updated_event_id)
             VALUES ('sf', 's', 'profile', 'Profile', 'occupation', 'smuggler', 0, ?1)",
            [&story.event],
        )
        .unwrap();
    let text = brief(&story, "S1").text;
    assert_eq!(
        section(&text, "From the bible:"),
        [
            "Mara Voss, occupation: harbour pilot (starting value; it changes at a time not tied to a scene)"
        ]
    );
}
