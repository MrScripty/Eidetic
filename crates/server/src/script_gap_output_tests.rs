use super::*;
use eidetic_core::contracts::{ChangeEventId, ScriptBlockId};

fn anchor(kind: ScriptBlockKind, text: &str) -> ScriptAnchor {
    ScriptAnchor {
        block_id: ScriptBlockId::new("block").unwrap(),
        revision_event_id: ChangeEventId(uuid::Uuid::from_u128(1)),
        block_kind: kind,
        start_byte: 0,
        end_byte: text.len() as u32,
        text: text.into(),
    }
}

fn action(text: &str) -> ScriptAnchor {
    anchor(ScriptBlockKind::Action, text)
}

#[test]
fn the_prompt_shows_every_passage_once_between_numbered_gaps() {
    let anchors = [
        action("  First — 雨.\n\n"),
        anchor(ScriptBlockKind::Dialogue, "Second."),
    ];
    let mut prompt = String::new();
    append_scene_with_gaps(&mut prompt, &anchors);
    append_answer_format(&mut prompt, &anchors);
    let mut from = 0;
    for part in [
        "[GAP 1]\n[ANCHOR 1 of 2 | between gap 1 and gap 2 | block_type=action]\n  First — 雨.\n\n",
        "[GAP 2]\n[ANCHOR 2 of 2 | between gap 2 and gap 3 | block_type=dialogue]\nSecond.\n",
        "[GAP 3]\n\nWrite the missing text for gaps 1 to 3",
        "[/GAP 3]",
    ] {
        from += prompt[from..].find(part).expect(part) + part.len();
    }
    assert_eq!(prompt.matches("First — 雨.").count(), 1);
}

#[test]
fn a_complete_answer_gives_one_text_per_gap() {
    let anchors = [action("Mine.")];
    assert_eq!(
        parse_gaps(
            "```\n[GAP 1]\nBefore.\n\n(beat)\n[/GAP 1]\n\n[GAP 2]\n[/GAP 2]\n```",
            &anchors
        )
        .unwrap(),
        ["Before.\n\n(beat)\n", ""]
    );
}

#[test]
fn incomplete_reordered_or_unlabelled_answers_are_refused() {
    let anchors = [action("Mine.")];
    for (output, reason) in [
        ("Plain prose.", GapRejection::OutsideGaps(1)),
        ("[GAP 1]\nA\n[/GAP 1]\n", GapRejection::MissingGap(2)),
        (
            "[GAP 1]\nA\n[/GAP 1]\n[GAP 2]\nB",
            GapRejection::MissingGap(2),
        ),
        ("[GAP 2]\nB\n[/GAP 2]\n", GapRejection::MissingGap(1)),
        ("[GAP 1]\nA\n[GAP 2]\nB", GapRejection::StrayLabel(3)),
        ("[GAP 1]\nA\n[ANCHOR 1]\n", GapRejection::StrayLabel(3)),
        (
            "[GAP 1]\nA\n[/GAP 1]\nMine.\n[GAP 2]\nB\n[/GAP 2]",
            GapRejection::OutsideGaps(4),
        ),
        (
            "[GAP 1]\nA\n[/GAP 1]\n[GAP 2]\nB\n[/GAP 2]\n[GAP 3]\nC\n[/GAP 3]",
            GapRejection::MissingGap(3),
        ),
        (
            "[GAP 1]\n[/GAP 1]\n[GAP 2]\n \n[/GAP 2]",
            GapRejection::NoNewText,
        ),
    ] {
        assert_eq!(parse_gaps(output, &anchors), Err(reason), "{output}");
    }
}

#[test]
fn a_repeated_passage_is_refused_wherever_it_appears() {
    let anchors = [action("Mine one.\n\nMine two."), action("Last.")];
    let output = "[GAP 1]\nA\n[/GAP 1]\n[GAP 2]\nB\n[/GAP 2]\n[GAP 3]\nC\n  Mine one.\nMine two.\nD\n[/GAP 3]";
    assert_eq!(
        parse_gaps(output, &anchors),
        Err(GapRejection::RepeatsAnchor { gap: 3, anchor: 1 })
    );
}

#[test]
fn a_character_cue_may_recur_but_not_right_beside_the_writers_cue() {
    let anchors = [anchor(ScriptBlockKind::Character, "MARA")];
    let answer = |one: &str, two: &str| {
        parse_gaps(
            &format!("[GAP 1]\n{one}\n[/GAP 1]\n[GAP 2]\n{two}\n[/GAP 2]"),
            &anchors,
        )
    };
    assert!(answer("MARA\nHello.", "Goodbye.\n\nMARA\nWait.").is_ok());
    assert_eq!(
        answer("She turns.\n\nMARA", "Goodbye."),
        Err(GapRejection::RepeatsAnchor { gap: 1, anchor: 1 })
    );
    assert_eq!(
        answer("She turns.", "MARA\nGoodbye."),
        Err(GapRejection::RepeatsAnchor { gap: 2, anchor: 1 })
    );
}

#[test]
fn the_preview_reads_as_the_scene_and_never_shows_labels() {
    let anchors = [action("Mine.")];
    let output = "[GAP 1]\nBefore.\n[/GAP 1]\n[GAP 2]\nAfter.\n[/GAP 2]\n";
    let mut preview = GapPreview::new(&anchors);
    let shown: String = output
        .chars()
        .map(|c| preview.push(&c.to_string()))
        .collect();
    assert_eq!(shown, "Before.\nMine.\nAfter.\n");
    assert_eq!(GapPreview::new(&[]).push("[GAP"), "[GAP");
}
