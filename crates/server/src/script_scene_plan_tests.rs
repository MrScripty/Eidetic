use super::*;
use eidetic_core::contracts::{ChangeEventId, ScriptBlockKind, ScriptLock, ScriptLockId};

use ScriptSpanProvenance::{AiGenerated, UserEdited};

fn segment() -> ScriptSegmentId {
    ScriptSegmentId::new("scene").unwrap()
}

fn saved(id: &str, text: &str, provenance: ScriptSpanProvenance) -> ScriptBlockProjection {
    let block_id = ScriptBlockId::new(id).unwrap();
    ScriptBlockProjection {
        revision_event_id: Some(ChangeEventId(uuid::Uuid::from_u128(id.len() as u128))),
        spans: vec![ScriptSpan {
            id: ScriptSpanId::new(format!("{id}.span.main")).unwrap(),
            block_id: block_id.clone(),
            start_byte: 0,
            end_byte: text.len() as u32,
            provenance,
        }],
        block: ScriptBlock {
            id: block_id,
            segment_id: segment(),
            block_kind: ScriptBlockKind::Action,
            text: text.into(),
            sort_order: 0,
        },
        locks: Vec::new(),
    }
}

fn draft(id: Option<&str>, kind: ScriptBlockKind, text: &str) -> SceneBlockDraft {
    SceneBlockDraft {
        block_id: id.map(|id| ScriptBlockId::new(id).unwrap()),
        block_kind: kind,
        text: text.into(),
    }
}

fn refs(before: &[ScriptBlockProjection]) -> Vec<SceneBlockRef> {
    before
        .iter()
        .map(|block| SceneBlockRef {
            block_id: block.block.id.clone(),
            revision_event_id: block.revision_event_id.unwrap(),
        })
        .collect()
}

fn run(before: &[ScriptBlockProjection], drafts: &[SceneBlockDraft]) -> Result<ScenePlan, String> {
    let id = segment();
    plan(before, &refs(before), &[(&id, drafts)], uuid::Uuid::nil())
}

fn owners(plan: &ScenePlan) -> Vec<(String, ScriptSpanProvenance)> {
    plan.scenes
        .iter()
        .flatten()
        .flat_map(|planned| {
            planned.spans.iter().map(|span| {
                let range = span.start_byte as usize..span.end_byte as usize;
                (
                    planned.block.text[range].to_owned(),
                    span.provenance.clone(),
                )
            })
        })
        .collect()
}

const PASSAGE: &str = "INT. LAMP ROOM - NIGHT\n\nThe lamp turns.\n\nMARA\nWhy now?";

#[test]
fn only_the_line_a_writer_changed_becomes_theirs() {
    let before = [saved("ai", PASSAGE, AiGenerated)];
    let plan = run(
        &before,
        &[
            draft(
                Some("ai"),
                ScriptBlockKind::SceneHeading,
                "INT. LAMP ROOM - NIGHT",
            ),
            draft(None, ScriptBlockKind::Action, "The lamp stops."),
            draft(None, ScriptBlockKind::Character, "MARA"),
            draft(None, ScriptBlockKind::Dialogue, "Why now?"),
        ],
    )
    .unwrap();
    assert_eq!(
        owners(&plan),
        [
            ("INT. LAMP ROOM - NIGHT".into(), AiGenerated),
            ("The lamp stops.".into(), UserEdited),
            ("MARA".into(), AiGenerated),
            ("Why now?".into(), AiGenerated),
        ]
    );
    assert_eq!(plan.scenes[0][0].block.id.as_str(), "ai");
    assert!(plan.removed.is_empty());
}

#[test]
fn unchanged_blocks_keep_their_identity_and_do_not_lend_their_author() {
    let before = [
        saved("a", "Rain.", AiGenerated),
        saved("bb", "Fog.", UserEdited),
    ];
    let plan = run(
        &before,
        &[
            draft(Some("a"), ScriptBlockKind::Action, "Rain."),
            draft(None, ScriptBlockKind::Action, "Rain."),
            draft(Some("bb"), ScriptBlockKind::Action, "Fog."),
        ],
    )
    .unwrap();
    let blocks = &plan.scenes[0];
    assert_eq!(
        blocks
            .iter()
            .map(|block| block.rewritten)
            .collect::<Vec<_>>(),
        [false, true, false]
    );
    assert_eq!(blocks[1].spans[0].provenance, UserEdited);
    assert_eq!(
        blocks
            .iter()
            .map(|block| block.block.sort_order)
            .collect::<Vec<_>>(),
        [0, 1, 2]
    );
}

#[test]
fn one_block_can_hold_both_authors_in_whole_lines() {
    let before = [saved("ai", "Fog rolls in.\nThe horn sounds.", AiGenerated)];
    let text = "Fog rolls in.\nIvo looks up. 雨\nThe horn sounds.";
    let plan = run(&before, &[draft(Some("ai"), ScriptBlockKind::Action, text)]).unwrap();
    assert_eq!(
        owners(&plan),
        [
            ("Fog rolls in.\n".into(), AiGenerated),
            ("Ivo looks up. 雨\n".into(), UserEdited),
            ("The horn sounds.".into(), AiGenerated),
        ]
    );
    let ids: BTreeSet<_> = plan.scenes[0][0]
        .spans
        .iter()
        .map(|span| &span.id)
        .collect();
    assert_eq!(ids.len(), 3);
}

#[test]
fn a_stale_or_damaged_draft_is_refused() {
    let before = [saved("a", "Rain.", UserEdited)];
    let id = segment();
    let mut stale = refs(&before);
    stale[0].revision_event_id = ChangeEventId(uuid::Uuid::from_u128(9));
    let keep = [draft(Some("a"), ScriptBlockKind::Action, "Rain.")];
    assert!(plan(&before, &stale, &[(&id, &keep)], uuid::Uuid::nil()).is_err());
    assert!(plan(&before, &[], &[(&id, &keep)], uuid::Uuid::nil()).is_err());
    let twice = [keep[0].clone(), keep[0].clone()];
    assert!(run(&before, &twice).is_err());
    assert!(
        run(
            &before,
            &[draft(Some("other"), ScriptBlockKind::Action, "x")]
        )
        .is_err()
    );
    assert!(run(&before, &[draft(Some("a"), ScriptBlockKind::Action, "  ")]).is_err());
}

#[test]
fn locked_text_can_move_down_but_not_change_or_leave() {
    let mut before = [saved("a", "Rain.", AiGenerated)];
    before[0].locks.push(ScriptLock {
        id: ScriptLockId::new("lock").unwrap(),
        span_id: before[0].spans[0].id.clone(),
        reason: "keep".into(),
    });
    let above = draft(None, ScriptBlockKind::Action, "Fog.");
    let keep = draft(Some("a"), ScriptBlockKind::Action, "Rain.");
    assert!(run(&before, &[above.clone(), keep]).is_ok());
    assert!(
        run(
            &before,
            &[draft(Some("a"), ScriptBlockKind::Action, "Snow.")]
        )
        .is_err()
    );
    assert!(
        run(
            &before,
            &[draft(Some("a"), ScriptBlockKind::Dialogue, "Rain.")]
        )
        .is_err()
    );
    assert!(run(&before, &[above]).is_err());
}

#[test]
fn text_moved_to_a_new_scene_keeps_its_author() {
    let before = [saved("ai", PASSAGE, AiGenerated)];
    let next = ScriptSegmentId::new("next").unwrap();
    let id = segment();
    let kept = [
        draft(
            Some("ai"),
            ScriptBlockKind::SceneHeading,
            "INT. LAMP ROOM - NIGHT",
        ),
        draft(None, ScriptBlockKind::Action, "The lamp turns."),
    ];
    let moved = [
        draft(None, ScriptBlockKind::SceneHeading, "EXT. PIER - DAWN"),
        draft(None, ScriptBlockKind::Character, "MARA"),
        draft(None, ScriptBlockKind::Dialogue, "Why now?"),
    ];
    let plan = plan(
        &before,
        &refs(&before),
        &[(&id, &kept), (&next, &moved)],
        uuid::Uuid::nil(),
    )
    .unwrap();
    let moved: Vec<_> = plan.scenes[1]
        .iter()
        .map(|block| {
            (
                block.block.segment_id.as_str(),
                block.spans[0].provenance.clone(),
            )
        })
        .collect();
    assert_eq!(
        moved,
        [
            ("next", UserEdited),
            ("next", AiGenerated),
            ("next", AiGenerated)
        ]
    );
}
