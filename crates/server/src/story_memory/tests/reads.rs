use std::collections::HashMap;

use super::super::facts::{Select, current, list, winner};
use super::super::order::StoryOrder;
use super::*;

#[test]
fn a_value_holds_from_the_scene_after_it_starts() {
    let mut story = Story::new(5);
    story.set(Writer, draft("mara", Kind::Location, "the harbour", 0));
    story.set(Writer, draft("mara", Kind::Location, "the cellar", 3));
    for (scene, place) in [
        (1, "the harbour"),
        (3, "the harbour"),
        (4, "the cellar"),
        (5, "the cellar"),
    ] {
        assert_eq!(
            story.true_at(scene, "mara"),
            [format!("Mara Voss is at {place}")],
            "S{scene}"
        );
    }
}

#[test]
fn a_flashback_sees_only_what_came_before_it_in_the_story() {
    let mut story = Story::new(5);
    story.set(Writer, draft("mara", Kind::Life, "alive", 0));
    story.set(Writer, draft("mara", Kind::Life, "dead", 2));
    story.set(Writer, draft("teo", Kind::Knows, "the tide times", 4));
    // S4 is shown late and happens before everything else.
    story.place(4, Some(StoryPlacement::BeforeStory)).unwrap();
    assert_eq!(story.true_at(4, "mara"), ["Mara Voss is alive"]);
    // What a flashback sets is known in every scene after it in the story.
    assert_eq!(story.true_at(1, "teo"), ["Teo Lind knows: the tide times"]);
    assert_eq!(story.true_at(5, "mara"), ["Mara Voss is dead"]);
    story.place(4, None).unwrap();
    assert_eq!(story.true_at(4, "mara"), ["Mara Voss is dead"]);
    assert!(story.true_at(1, "teo").is_empty());
}

#[test]
fn facts_move_with_their_scene() {
    let mut story = Story::new(4);
    story.set(Writer, draft("mara", Kind::Health, "broken wrist", 2));
    assert_eq!(story.true_at(3, "mara").len(), 1);
    story.move_scene(2, 9_000);
    assert!(story.true_at(3, "mara").is_empty());
    assert!(story.true_at(4, "mara").is_empty());
    assert_eq!(story.later_than(3, "mara").len(), 1);
    story.move_scene(2, 500);
    assert_eq!(story.true_at(1, "mara").len(), 1);
}

#[test]
fn two_values_in_one_scene_settle_by_their_order() {
    let mut story = Story::new(3);
    story.set(Ai, draft("mara", Kind::Location, "the stairs", 1));
    story.set(Ai, draft("mara", Kind::Location, "the roof", 1));
    assert_eq!(story.true_at(2, "mara"), ["Mara Voss is at the roof"]);
    // Scenes at the same time on screen fall back to their order, then id.
    story.move_scene(2, 1_000);
    let (order, _) = story.rank(1);
    assert_eq!(
        order.scenes.iter().map(|s| s.number).collect::<Vec<_>>(),
        [1, 2, 3]
    );
}

#[test]
fn deleting_a_scene_drops_what_started_there_and_reopens_what_stopped_there() {
    let mut story = Story::new(5);
    let mut wound = draft("mara", Kind::Health, "limping", 1);
    wound.until_scene = Some(node(3));
    story.set(Writer, wound);
    story.set(Writer, draft("mara", Kind::Location, "the harbour", 0));
    story.set(Writer, draft("mara", Kind::Location, "the roof", 2));
    assert_eq!(story.true_at(4, "mara"), ["Mara Voss is at the roof"]);
    story.delete_scene(2);
    assert_eq!(story.true_at(4, "mara"), ["Mara Voss is at the harbour"]);
    story.delete_scene(3);
    assert_eq!(
        story.true_at(4, "mara"),
        ["Mara Voss is at the harbour", "Mara Voss, health: limping"]
    );
    // Undoing the delete brings the facts and the handle back.
    story.add_scene(2, "Scene 2");
    assert_eq!(story.true_at(4, "mara")[0], "Mara Voss is at the roof");
}

#[test]
fn an_ai_fact_goes_with_the_scene_that_says_it_and_a_writers_stays() {
    let mut story = Story::new(4);
    let mut brother = draft("teo", Kind::Trait, "has a brother", 0);
    brother.stated_scene = Some(node(3));
    story.set(Ai, brother.clone());
    brother.value = Some("is left-handed".into());
    story.set(Writer, brother);
    assert_eq!(story.true_at(1, "teo").len(), 2);
    story.delete_scene(3);
    assert_eq!(story.true_at(1, "teo"), ["Teo Lind, trait: is left-handed"]);
}

#[test]
fn an_object_has_one_holder_and_no_place_of_its_own_while_held() {
    let mut story = Story::new(6);
    story.set(
        Writer,
        draft("key", Kind::Location, "a hook by the door", 0),
    );
    story.set(Writer, holds("mara", "key", 1));
    story.set(Writer, holds("teo", "key", 3));
    assert_eq!(
        story.true_at(1, "key"),
        ["brass key is at a hook by the door"]
    );
    assert_eq!(story.true_at(2, "key"), ["Mara Voss holds brass key"]);
    assert_eq!(story.true_at(4, "key"), ["Teo Lind holds brass key"]);
    let mut dropped = holds("teo", "key", 4);
    dropped.negated = true;
    story.set(Writer, dropped);
    assert_eq!(
        story.true_at(5, "teo"),
        ["Teo Lind does not hold brass key"]
    );
    assert!(
        !story
            .true_at(5, "mara")
            .contains(&"Mara Voss holds brass key".into())
    );
}

#[test]
fn a_deleted_bible_entry_does_not_hide_the_one_before() {
    let mut story = Story::new(4);
    story.set(Writer, holds("mara", "key", 1));
    story.set(Writer, holds("teo", "key", 2));
    story.delete_entry("teo");
    assert_eq!(story.true_at(4, "key"), ["Mara Voss holds brass key"]);
}

#[test]
fn a_fact_said_late_but_true_from_the_start_is_current_everywhere() {
    let mut story = Story::new(5);
    let mut scar = draft("mara", Kind::Appearance, "scar on her left hand", 0);
    scar.stated_scene = Some(node(5));
    let from_start = story.set(Writer, scar);
    let only_later = story.set(Writer, draft("mara", Kind::Trait, "smokes again", 5));
    assert_eq!(story.facts_at(1, "mara")[0].number, from_start);
    assert_eq!(story.later_than(1, "mara"), [only_later]);
}

#[test]
fn events_are_never_a_current_state() {
    let mut story = Story::new(3);
    story.set(Writer, draft("mara", Kind::Event, "burned the letters", 1));
    assert!(story.true_at(3, "mara").is_empty());
    let answer = story
        .memory(|m| m.look_up(&["Mara".into()], "S3", Some(Kind::Event)))
        .unwrap();
    assert!(
        answer.text.contains("burned the letters (in S1, writer)"),
        "{}",
        answer.text
    );
}

#[test]
fn beliefs_stand_apart_from_the_truth_and_wrong_ones_are_marked() {
    let mut story = Story::new(4);
    let truth = story.set(Writer, holds("mara", "key", 1));
    let mut belief = holds("teo", "key", 1);
    belief.holder = Some(entry("teo"));
    belief.stance = Some(StoryFactStance::Believes);
    story.set(Writer, belief);
    let answer = story
        .memory(|m| m.look_up(&["brass key".into()], "S3", None))
        .unwrap();
    assert!(
        answer
            .text
            .contains("Mara Voss holds brass key (since S1, writer)")
    );
    assert!(
        answer.text.contains(&format!(
            "Teo Lind believes: Teo Lind holds brass key (since S1, writer) - wrong, see F{truth}"
        )),
        "{}",
        answer.text
    );
}

#[test]
fn placement_cycles_are_refused_with_the_scenes_named() {
    let mut story = Story::new(4);
    story
        .place(1, Some(StoryPlacement::After { scene: node(2) }))
        .unwrap();
    story
        .place(2, Some(StoryPlacement::After { scene: node(3) }))
        .unwrap();
    let before = story.events();
    let error = story
        .place(3, Some(StoryPlacement::After { scene: node(1) }))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("S3 Scene 3") && error.contains("S1 Scene 1"),
        "{error}"
    );
    assert!(
        story
            .place(3, Some(StoryPlacement::Before { scene: node(3) }))
            .is_err()
    );
    assert_eq!(story.events(), before);
    // A deleted anchor puts the scene back where it is shown, and says so.
    story.delete_scene(3);
    let (order, _) = story.rank(2);
    assert!(order.get(2).unwrap().lost_anchor);
}

/// The query and the plain rule must agree on stories nobody thought of.
#[test]
fn the_query_matches_the_plain_rule_on_random_stories() {
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut random = move |below: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % u64::from(below)) as u32
    };
    let kinds = [Kind::Location, Kind::Restraint, Kind::Life, Kind::Condition];
    let mut compared = 0;
    for _ in 0..40 {
        let story = Story::new(9);
        let event = story.event.clone();
        for index in 0..40 {
            let kind = kinds[random(4) as usize];
            let scene = |pick: u32| (pick > 0).then_some(pick);
            let subject = ["mara", "teo"][random(2) as usize];
            story
                .conn
                .execute(
                    "INSERT INTO story_facts (id, address, subject_node_id, kind, value_text,
                        negated, from_scene, from_order, until_scene, stated_scene, source, status,
                        created_event_id, updated_event_id)
                     VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12)",
                    params![
                        format!("fact-{index}"),
                        format!("{subject}|{}", kind.as_str()),
                        subject,
                        kind.as_str(),
                        format!("value {index}"),
                        scene(random(10)),
                        random(3),
                        if random(3) == 0 {
                            scene(random(10))
                        } else {
                            None
                        },
                        scene(random(10)),
                        ["writer", "ai", "imported"][random(3) as usize],
                        ["current", "current", "current", "question", "retired"]
                            [random(5) as usize],
                        event
                    ],
                )
                .unwrap();
        }
        for (scene, start) in [(3, 9_500), (7, 200)] {
            story.move_scene(scene, start);
        }
        story.delete_scene(5);
        let order = StoryOrder::load(&story.conn).unwrap();
        let all = list(&story.conn, "f.status = 'current' AND f.number > ?1", 0).unwrap();
        let mut by_address: HashMap<&str, Vec<&Fact>> = HashMap::new();
        for fact in &all {
            by_address.entry(&fact.address).or_default().push(fact);
        }
        let ids = ["mara".to_owned(), "teo".to_owned()];
        for at in 0..=order.scenes.len() {
            let mut expected: Vec<u32> = by_address
                .values()
                .filter_map(|facts| winner(facts, &order, at))
                .map(|fact| fact.number)
                .collect();
            expected.sort_unstable();
            let found: Vec<u32> = current(&story.conn, &order, at, &Select::About(&ids))
                .unwrap()
                .iter()
                .map(|fact| fact.number)
                .collect();
            assert_eq!(found, expected, "as scene {at} begins");
            compared += expected.len();
        }
    }
    assert!(compared > 300, "only {compared} facts compared");
}
