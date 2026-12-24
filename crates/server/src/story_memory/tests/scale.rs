use std::time::Instant;

use serde_json::json;

use super::super::render::estimated_tokens;
use super::super::tools::{StoryTool, StoryTools};
use super::*;

const SCENES: u32 = 500;
const FACTS: u32 = 5_000;
const PEOPLE: u32 = 80;

/// 500 scenes of 12 lines, 5,000 facts about 80 people and 40 objects.
fn large_story() -> Story {
    let story = Story::new(0);
    story.conn.execute_batch("BEGIN").unwrap();
    for scene in 1..=SCENES {
        story.add_scene(scene, &format!("Scene {scene}"));
        let (a, b) = (scene % PEOPLE, (scene * 7 + 1) % PEOPLE);
        story.notes(
            scene,
            &format!("Person{a} Lane meets Person{b} Lane at the Old Pier."),
        );
        let lines: Vec<String> = (0..12)
            .map(|line| format!("Person{a} walks past window {line} and says nothing of thing{b}."))
            .collect();
        let lines: Vec<(&str, &str, bool)> = lines
            .iter()
            .map(|line| ("action", line.as_str(), false))
            .collect();
        story.script(scene, &lines);
    }
    for person in 0..PEOPLE {
        story.add_entry(
            &format!("p{person}"),
            "character",
            &format!("Person{person} Lane"),
        );
        story.field(&format!("p{person}"), "occupation", "works the ferry");
    }
    for object in 0..40 {
        story.add_entry(&format!("o{object}"), "prop", &format!("Object {object}"));
    }
    let kinds = Kind::ALL;
    for index in 0..FACTS {
        let subject = format!("p{}", index % PEOPLE);
        let kind = kinds[(index / PEOPLE) as usize % kinds.len()];
        let scene = index * 37 % SCENES + 1;
        let object = (kind == Kind::Holds).then(|| format!("o{}", index % 40));
        let value = object
            .is_none()
            .then(|| format!("detail number {index} of the story"));
        let address = match (&object, kind) {
            (Some(object), _) => format!("{object}|held"),
            (_, Kind::Event) => format!("event|f{index}"),
            (_, kind) if kind.holds_one_value() => format!("{subject}|{}", kind.as_str()),
            _ => format!(
                "{subject}|{}||detail number {index} of the story",
                kind.as_str()
            ),
        };
        story
            .conn
            .execute(
                "INSERT INTO story_facts (id, address, subject_node_id, kind, object_node_id, value_text,
                    negated, from_scene, from_order, stated_scene, source, status, created_event_id, updated_event_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, 0, ?7, ?8, 'current', ?9, ?9)",
                params![
                    format!("f{index}"), address, subject, kind.as_str(), object, value, scene,
                    if index % 3 == 0 { "writer" } else { "ai" }, story.event
                ],
            )
            .unwrap();
    }
    story.conn.execute_batch("COMMIT").unwrap();
    story
}

/// Prints times with `--nocapture`; only sizes are checked, as times depend on
/// the machine.
#[test]
fn answers_stay_small_at_500_scenes_and_5000_facts() {
    let story = large_story();
    if let Ok(copy) = std::env::var("KEEP_LARGE_STORY") {
        story.conn.execute("VACUUM INTO ?1", [copy]).unwrap();
    }
    let mut tools =
        StoryTools::open(&story.path, StoryTool::ALL, Uuid::new_v4().to_string()).unwrap();
    let args = |tool: &str, scene: u32, round: u32| match tool {
        "scene_brief" | "read_scene" => json!({"scene": format!("S{scene}")}),
        "look_up" => json!({"about": [format!("Person{} Lane", scene % PEOPLE)], "scene": scene}),
        "find_in_script" => {
            json!({"scene": scene, "words": format!("Person{} window", scene % PEOPLE)})
        }
        "record_facts" => json!({"scene": scene, "facts": [{
            "about": format!("Person{} Lane", scene % PEOPLE), "kind": "trait",
            "value": format!("new detail {scene} {round}")
        }]}),
        _ => json!({"fact": format!("F{}", scene * 9)}),
    };
    println!("tool | median ms | worst ms | largest reply, characters (about tokens)");
    for (tool, limit) in [
        ("scene_brief", 6_000),
        ("look_up", 6_000),
        ("find_in_script", 2_000),
        ("read_scene", 8_200),
        ("scenes_affected", 4_500),
        ("record_facts", 2_000),
    ] {
        let mut times = Vec::new();
        let mut largest = 0;
        for round in 0..25 {
            let scene = 499 - round * 19;
            let started = Instant::now();
            let reply = tools.call(tool, &args(tool, scene, round));
            times.push(started.elapsed().as_secs_f64() * 1_000.0);
            assert!(!reply.is_error, "{tool}: {}", reply.text);
            let size = reply.text.chars().count();
            assert!(size <= limit, "{tool} returned {size} characters");
            if size > largest {
                largest = size;
            }
        }
        times.sort_by(f64::total_cmp);
        println!(
            "{tool} | {:.1} | {:.1} | {largest} ({})",
            times[12],
            times[24],
            estimated_tokens(&"x".repeat(largest))
        );
    }
}

/// A person's facts must come from indexes, however long the story is.
#[test]
fn fact_reads_never_scan_the_fact_table() {
    let story = Story::new(3);
    let order = StoryOrder::load(&story.conn).unwrap();
    let plans = std::cell::RefCell::new(Vec::new());
    for sql in super::super::facts::queries() {
        let mut statement = story
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap();
        let mut rows = statement
            .query(
                rusqlite::named_params! {":ranks": order.ranks_json(), ":at": 1, ":which": "[\"mara\"]"},
            )
            .unwrap();
        while let Some(row) = rows.next().unwrap() {
            plans.borrow_mut().push(row.get::<_, String>(3).unwrap());
        }
    }
    let plans = plans.into_inner();
    assert!(
        plans
            .iter()
            .any(|step| step.contains("idx_story_facts_address"))
    );
    for step in &plans {
        assert!(
            !["SCAN f", "SCAN story_facts", "SCAN sn", "SCAN o", "SCAN h"]
                .iter()
                .any(|scan| step == scan || step.starts_with(&format!("{scan} "))),
            "{step}\nin {plans:#?}"
        );
    }
}
