use super::*;
use eidetic_core::contracts::{
    ScriptBlock, ScriptBlockKind, ScriptLock, ScriptLockId, ScriptSegmentId,
};

/// A block built from `(text, owner, locked)` parts; `None` leaves text without
/// a span.
pub(crate) fn block(
    id: &str,
    parts: &[(&str, Option<ScriptSpanProvenance>, bool)],
) -> ScriptBlockProjection {
    let block_id = ScriptBlockId::new(id).unwrap();
    let mut text = String::new();
    let mut spans = Vec::new();
    let mut locks = Vec::new();
    for (index, (part, provenance, locked)) in parts.iter().enumerate() {
        let start = text.len();
        text.push_str(part);
        let Some(provenance) = provenance else {
            continue;
        };
        let span_id = ScriptSpanId::new(format!("{id}.{index}")).unwrap();
        if *locked {
            locks.push(ScriptLock {
                id: ScriptLockId::new(format!("{id}.{index}.lock")).unwrap(),
                span_id: span_id.clone(),
                reason: "keep".into(),
            });
        }
        spans.push(ScriptSpan {
            id: span_id,
            block_id: block_id.clone(),
            start_byte: start as u32,
            end_byte: text.len() as u32,
            provenance: provenance.clone(),
        });
    }
    ScriptBlockProjection {
        block: ScriptBlock {
            id: block_id,
            segment_id: ScriptSegmentId::new("segment").unwrap(),
            block_kind: ScriptBlockKind::Action,
            text,
            sort_order: 0,
        },
        revision_event_id: Some(ChangeEventId(uuid::Uuid::from_u128(7))),
        spans,
        locks,
    }
}

const AI: Option<ScriptSpanProvenance> = Some(ScriptSpanProvenance::AiGenerated);
const USER: Option<ScriptSpanProvenance> = Some(ScriptSpanProvenance::UserEdited);

/// `(text, provenance, id)` of every span, after checking the ranges.
fn owners(text: &str, spans: &[ScriptSpan]) -> Vec<(String, ScriptSpanProvenance, String)> {
    let mut end = 0;
    spans
        .iter()
        .map(|span| {
            assert!(span.start_byte >= end, "spans are ordered and disjoint");
            end = span.end_byte;
            (
                text[span.start_byte as usize..span.end_byte as usize].to_owned(),
                span.provenance.clone(),
                span.id.as_str().to_owned(),
            )
        })
        .collect()
}

fn edited(before: &ScriptBlockProjection, text: &str) -> Vec<(String, ScriptSpanProvenance)> {
    let spans = respan(
        before,
        text,
        ScriptSpanProvenance::UserEdited,
        uuid::Uuid::from_u128(1),
    )
    .unwrap();
    let ids: std::collections::BTreeSet<_> = spans.iter().map(|span| &span.id).collect();
    assert_eq!(ids.len(), spans.len(), "span identities are unique");
    owners(text, &spans)
        .into_iter()
        .map(|(text, provenance, _)| (text, provenance))
        .collect()
}

#[test]
fn editing_one_line_makes_only_that_line_the_writers() {
    let before = block("b", &[("Rain.\nA door — 雨.\nSilence.\n", AI, false)]);
    assert_eq!(
        edited(&before, "Rain.\nA window — 雨.\nSilence.\n"),
        [
            ("Rain.\n".into(), ScriptSpanProvenance::AiGenerated),
            ("A window — 雨.\n".into(), ScriptSpanProvenance::UserEdited),
            ("Silence.\n".into(), ScriptSpanProvenance::AiGenerated),
        ]
    );
}

#[test]
fn inserted_appended_and_deleted_lines_leave_other_owners_alone() {
    let before = block("b", &[("One.\nTwo.\nThree.", AI, false)]);
    assert_eq!(
        edited(&before, "One.\nNew.\nTwo.\nThree.\nLast."),
        [
            ("One.\n".into(), ScriptSpanProvenance::AiGenerated),
            ("New.\n".into(), ScriptSpanProvenance::UserEdited),
            ("Two.\nThree.\n".into(), ScriptSpanProvenance::AiGenerated),
            ("Last.".into(), ScriptSpanProvenance::UserEdited),
        ]
    );
    assert_eq!(
        edited(&before, "One.\nThree."),
        [("One.\nThree.".into(), ScriptSpanProvenance::AiGenerated)]
    );
}

#[test]
fn replacing_a_whole_block_keeps_its_span_identity() {
    let before = block("b", &[("Old line.", AI, false)]);
    let spans = respan(
        &before,
        "New line.",
        ScriptSpanProvenance::UserEdited,
        uuid::Uuid::from_u128(1),
    )
    .unwrap();
    assert_eq!(
        owners("New line.", &spans),
        [(
            "New line.".into(),
            ScriptSpanProvenance::UserEdited,
            "b.0".into()
        )]
    );
}

#[test]
fn reviewed_ai_text_does_not_take_over_lines_the_writer_kept() {
    let before = block("b", &[("Mine.\n", USER, false), ("Draft.\n", AI, false)]);
    let spans = respan(
        &before,
        "Mine.\nBetter draft.\n",
        ScriptSpanProvenance::AiGenerated,
        uuid::Uuid::from_u128(1),
    )
    .unwrap();
    assert_eq!(
        owners("Mine.\nBetter draft.\n", &spans),
        [
            (
                "Mine.\n".into(),
                ScriptSpanProvenance::UserEdited,
                "b.0".into()
            ),
            (
                "Better draft.\n".into(),
                ScriptSpanProvenance::AiGenerated,
                "b.1".into()
            ),
        ]
    );
}

#[test]
fn locked_text_inside_an_edited_line_keeps_its_span() {
    let before = block(
        "b",
        &[
            ("He says ", AI, false),
            ("never", AI, true),
            (" twice.", AI, false),
        ],
    );
    let text = "He says never once.";
    let spans = respan(
        &before,
        text,
        ScriptSpanProvenance::UserEdited,
        uuid::Uuid::from_u128(1),
    )
    .unwrap();
    let locked = spans.iter().find(|span| span.id.as_str() == "b.1").unwrap();
    assert_eq!(locked, &before.spans[1]);
    assert_eq!(owners(text, &spans).len(), 3);
}

#[test]
fn emptied_and_line_ending_changes_keep_valid_ranges() {
    let before = block("b", &[("One.\nTwo.", AI, false)]);
    assert_eq!(
        edited(&before, ""),
        [(String::new(), ScriptSpanProvenance::UserEdited)]
    );
    assert_eq!(
        edited(&before, "One.\r\nTwo.\r\n"),
        [("One.\r\nTwo.\r\n".into(), ScriptSpanProvenance::AiGenerated)]
    );
}

#[test]
fn overlapping_spans_resolve_to_the_more_protected_owner() {
    let mut before = block("b", &[("Mine. Draft.", AI, false)]);
    let mut user = before.spans[0].clone();
    user.id = ScriptSpanId::new("b.user").unwrap();
    user.end_byte = 5;
    user.provenance = ScriptSpanProvenance::UserEdited;
    before.spans.push(user);
    let owned = owned_text(&before).unwrap();
    assert_eq!(owned.len(), 2);
    assert!(owned[0].is_writer_owned() && !owned[1].is_writer_owned());
    assert_eq!(owned[0].range, 0..5);
}

#[test]
fn a_span_that_splits_a_character_is_refused() {
    let mut before = block("b", &[("雨", AI, false)]);
    before.spans[0].end_byte = 1;
    assert!(owned_text(&before).is_err());
}
