use serde_json::{Value, json};

use super::super::tools::{StoryTool, StoryTools, ToolReply};
use super::*;

fn open(story: &Story) -> StoryTools {
    StoryTools::open(&story.path, StoryTool::ALL, Uuid::new_v4().to_string()).unwrap()
}

fn ok(reply: ToolReply) -> String {
    assert!(!reply.is_error, "{}", reply.text);
    reply.text
}

fn error(reply: ToolReply) -> String {
    assert!(reply.is_error, "{}", reply.text);
    assert!(!reply.changed);
    reply.text
}

fn small_story() -> Story {
    let mut story = Story::new(5);
    story.field("mara", "aliases", "The Pilot, Em");
    story.set(Writer, holds("mara", "key", 1));
    story.script(2, &[("action", "The brass key turns in the lock.", false)]);
    story.script(4, &[("action", "The key snaps.", false)]);
    story
}

#[test]
fn every_tool_answers_in_plain_lines_without_database_ids() {
    let story = small_story();
    let mut tools = open(&story);
    let calls = [
        ("scene_brief", json!({"scene": "S3"})),
        ("look_up", json!({"about": ["Mara"], "scene": "S3"})),
        ("find_in_script", json!({"scene": "S3", "words": "key"})),
        ("read_scene", json!({"scene": "S2"})),
        (
            "record_facts",
            json!({"scene": "S3", "facts": [
                {"about": "Teo", "kind": "location", "value": "the cellar"},
                {"about": "Mara", "kind": "relationship", "value": "no longer trusts him", "with": "Teo"}
            ]}),
        ),
        ("scenes_affected", json!({"fact": "F1"})),
    ];
    let mut texts = Vec::new();
    for (name, args) in &calls {
        let text = ok(tools.call(name, args));
        for id in ["mara", "teo", "pier", "cellar", "block.", "segment."] {
            assert!(
                !text.contains(id) || id == "cellar",
                "{name} shows {id}: {text}"
            );
        }
        assert!(!text.contains("0000-"), "{text}");
        texts.push(text);
    }
    assert_eq!(
        texts[1],
        "True as S3 Scene 3 begins:\nF1 Mara Voss holds brass key (since S1, writer)\nFrom the bible:\nMara Voss, aliases: The Pilot, Em"
    );
    assert_eq!(
        texts[2],
        "S2 Scene 2 line 1: The brass key turns in the lock."
    );
    assert_eq!(
        texts[4],
        "1. saved. F2 Teo Lind is at Cellar (since S3, AI)\n2. saved. F3 Mara Voss to Teo Lind: no longer trusts him (since S3, AI)"
    );
    assert_eq!(tools.given(), [1]);
}

#[test]
fn arguments_are_read_as_models_really_send_them() {
    let story = small_story();
    let mut tools = open(&story);
    let expected = ok(tools.call("look_up", &json!({"about": ["Mara Voss"], "scene": "S3"})));
    for args in [
        json!({"about": "mara", "scene": 3}),
        json!({"about": ["Voss"], "scene": "s3"}),
        json!({"about": ["Em"], "scene": "Scene 3"}),
        json!({"about": ["the pilot"], "scene": "S3 Scene 3"}),
        json!({"about": ["Marra"], "scene": "S3", "kind": null}),
        Value::String("{\"about\": [\"Mara\"], \"scene\": \"S3\"}".into()),
    ] {
        assert_eq!(ok(tools.call("look_up", &args)), expected, "{args}");
    }
    let extra = ok(tools.call(
        "look_up",
        &json!({"about": ["Mara"], "scene": "S3", "limit": 5}),
    ));
    assert!(extra.ends_with("(look_up takes no \"limit\"; ignored.)"));
    let as_text = json!({"scene": "S3", "facts": "[{\"about\": \"Teo\", \"kind\": \"life\", \"value\": \"alive\"}]"});
    ok(tools.call("record_facts", &as_text));
}

#[test]
fn every_error_says_what_to_send_instead() {
    let story = small_story();
    story.add_entry("mara2", "character", "Mara Quill");
    let mut tools = open(&story);
    let fact = |fact: Value| json!({"scene": "S3", "facts": [fact]});
    for (name, args, hints) in [
        (
            "look_up",
            json!({}),
            vec!["\"about\" and \"scene\"", "{\"about\""],
        ),
        (
            "look_up",
            json!({"scene": "S3"}),
            vec!["needs \"about\"", "Send it like"],
        ),
        (
            "look_up",
            json!({"about": ["Mara"], "scene": "S3"}),
            vec!["Mara Voss (character)", "Mara Quill", "Send one of these"],
        ),
        (
            "look_up",
            json!({"about": ["Ned"], "scene": "S3"}),
            vec!["not in the story bible"],
        ),
        (
            "look_up",
            json!({"about": ["Teo"], "scene": "S99"}),
            vec!["S1 to S5", "\"S1\""],
        ),
        (
            "look_up",
            json!({"about": ["Teo"], "scene": "S3", "kind": "mood"}),
            vec!["Use one of: location"],
        ),
        ("look_up", json!([1]), vec!["one JSON object"]),
        (
            "recall",
            json!({}),
            vec!["Use one of: scene_brief, look_up"],
        ),
        (
            "read_scene",
            json!({"scene": "S2", "from_line": 9}),
            vec!["has 1 lines", "between 1 and 1"],
        ),
        (
            "find_in_script",
            json!({"scene": "S2", "words": "?!"}),
            vec!["one or more words"],
        ),
        ("scenes_affected", json!({"fact": "key"}), vec!["\"F31\""]),
        ("scenes_affected", json!({"fact": "F404"}), vec!["look_up"]),
        (
            "record_facts",
            fact(json!({"kind": "life", "value": "dead"})),
            vec!["no \"about\""],
        ),
        (
            "record_facts",
            fact(json!({"about": "Teo", "kind": "life", "value": "alive", "until": "S4"})),
            vec!["no \"until\"", "Its fields are"],
        ),
        (
            "record_facts",
            fact(json!({"about": "Teo", "kind": "relationship", "value": "friends"})),
            vec!["\"with\""],
        ),
        (
            "record_facts",
            fact(json!({"about": "Teo", "kind": "goal", "value": "leave", "since": "S5"})),
            vec!["happens after S3"],
        ),
        (
            "record_facts",
            fact(json!({"about": "Teo", "kind": "life", "value": "dead", "stance": "believes"})),
            vec!["\"holder\""],
        ),
        (
            "record_facts",
            fact(json!({"about": "Teo", "kind": "condition", "value": "nervous"})),
            vec!["passes within a scene"],
        ),
        (
            "record_facts",
            json!({"scene": "S3", "facts": ["Teo is dead"]}),
            vec!["Each fact is an object"],
        ),
    ] {
        let text = error(tools.call(name, &args));
        for hint in hints {
            assert!(text.contains(hint), "{name} {args}: {text}");
        }
    }
}

#[test]
fn entries_that_share_a_name_can_still_be_told_apart() {
    let mut story = small_story();
    story.add_entry("other", "character", "Mara Voss");
    story.set(Writer, draft("other", Kind::Life, "dead", 0));
    let mut tools = open(&story);
    let text = error(tools.call("look_up", &json!({"about": ["Mara"], "scene": "S3"})));
    assert!(text.contains("Mara Voss #1 (character), Mara Voss #2 (character)"));
    let ask = |name: &str| json!({"about": [name], "scene": "S3"});
    let both = ["Mara Voss #1 (character)", "Mara Voss #2"]
        .map(|name| ok(tools.call("look_up", &ask(name))));
    assert!(both[0].contains("brass key") && !both[0].contains("dead"));
    assert!(both[1].contains("Mara Voss is dead"));
}

#[test]
fn one_bad_fact_does_not_lose_the_good_ones() {
    let mut story = small_story();
    story.set(Writer, draft("mara", Kind::Life, "alive", 1));
    let mut tools = open(&story);
    let reply = tools.call(
        "record_facts",
        &json!({"scene": "S3", "facts": [
            {"about": "Nobody", "kind": "life", "value": "dead"},
            {"about": "Teo", "kind": "trait", "value": "can't swim", "since": "start"},
            {"about": "Mara", "kind": "life", "value": "dead"}
        ]}),
    );
    assert!(reply.changed);
    let text = ok(reply);
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].starts_with("1. not saved. \"Nobody\" is not in the story bible"));
    assert_eq!(
        lines[1],
        "2. saved. F3 Teo Lind, trait: can't swim (from the start, said in S3, AI)"
    );
    assert!(lines[2].starts_with(
        "3. not used. It disagrees with the writer's F2 Mara Voss is alive (since S1, writer)."
    ));
    assert!(lines[3].starts_with("Send only the facts that were not saved"));
    // It was true from the start, so the first scene has it too.
    let first = ok(tools.call(
        "look_up",
        &json!({"about": ["Teo"], "scene": "S1", "kind": "trait"}),
    ));
    assert!(first.contains("F3 Teo Lind"));
}

#[test]
fn later_facts_and_lines_are_always_labelled() {
    let mut story = small_story();
    story.set(Writer, draft("teo", Kind::Life, "dead", 4));
    let mut tools = open(&story);
    let text = ok(tools.call("look_up", &json!({"about": ["Teo"], "scene": "S2"})));
    let (now, later) = text
        .split_once("Settled later, not true yet in S2")
        .unwrap();
    assert!(!now.contains("dead") && later.contains("Teo Lind is dead (since S4, writer)"));
    let text = ok(tools.call("find_in_script", &json!({"words": "snaps", "scene": "S2"})));
    assert!(text.contains("include_later"));
    let text = ok(tools.call(
        "find_in_script",
        &json!({"words": "snaps", "scene": "S2", "include_later": "true"}),
    ));
    assert_eq!(
        text,
        "S4 Scene 4 line 1 (later than S2, not known yet): The key snaps."
    );
}

#[test]
fn readers_cannot_write_and_a_read_only_open_changes_nothing() {
    let story = small_story();
    let mut reader = StoryTools::open(&story.path, StoryTool::READERS, "r").unwrap();
    assert!(
        reader
            .specs()
            .iter()
            .all(|tool| tool.name != "record_facts")
    );
    let text = error(reader.call("record_facts", &json!({"scene": "S1", "facts": []})));
    assert!(text.contains("Use one of: scene_brief"));
    ok(reader.call("scene_brief", &json!({"scene": "S1"})));

    story
        .conn
        .execute_batch("DROP TABLE story_scene_receipts")
        .unwrap();
    let old = StoryTools::open(&story.path, StoryTool::READERS, "r")
        .err()
        .unwrap();
    assert!(old.contains("Open it once in Eidetic"), "{old}");
}

#[test]
fn schemas_are_closed_with_their_arguments_in_order() {
    fn check(schema: &Value) {
        assert_eq!(schema["additionalProperties"], false);
        let names: Vec<&String> = schema["properties"].as_object().unwrap().keys().collect();
        assert!(names.is_sorted(), "{names:?}");
        for name in schema["required"].as_array().unwrap() {
            assert!(schema["properties"].get(name.as_str().unwrap()).is_some());
        }
    }
    let mut size = 0;
    for tool in StoryTool::ALL {
        let spec = tool.spec();
        check(&spec.parameters);
        size += spec.description.len() + spec.parameters.to_string().len();
    }
    check(&StoryTool::RecordFacts.spec().parameters["properties"]["facts"]["items"]);
    assert!(size < 5_500, "tool definitions are {size} characters");
}
