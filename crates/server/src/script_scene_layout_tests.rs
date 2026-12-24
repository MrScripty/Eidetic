use super::*;
use crate::script_span_ownership::tests::block;

const AI: Option<ScriptSpanProvenance> = Some(ScriptSpanProvenance::AiGenerated);
const USER: Option<ScriptSpanProvenance> = Some(ScriptSpanProvenance::UserEdited);
const IMPORTED: Option<ScriptSpanProvenance> = Some(ScriptSpanProvenance::Imported);
const WRITE: uuid::Uuid = uuid::Uuid::from_u128(9);

fn node() -> NodeId {
    NodeId(uuid::Uuid::from_u128(3))
}

fn anchors(blocks: &[ScriptBlockProjection]) -> Vec<String> {
    let scene = SceneLayout::read(blocks).unwrap().receipt().unwrap();
    for anchor in &scene.anchors {
        let source = blocks
            .iter()
            .find(|block| block.block.id == anchor.block_id)
            .unwrap();
        assert_eq!(
            source.block.text[anchor.start_byte as usize..anchor.end_byte as usize],
            anchor.text
        );
    }
    scene.anchors.into_iter().map(|a| a.text).collect()
}

fn assemble<'a>(blocks: &'a [ScriptBlockProjection], gaps: &[&str]) -> AssembledScene<'a> {
    let gaps: Vec<String> = gaps.iter().map(|gap| gap.to_string()).collect();
    SceneLayout::read(blocks)
        .unwrap()
        .assemble(node(), &gaps, WRITE)
        .unwrap()
}

fn texts<'a>(scene: &'a AssembledScene<'_>) -> Vec<&'a str> {
    scene.blocks.iter().map(|b| b.block.text.as_str()).collect()
}

#[test]
fn anchors_are_the_writers_whole_lines_in_script_order() {
    let blocks = [
        block(
            "a",
            &[
                ("Draft one.\nShe ", AI, false),
                ("never", USER, false),
                (" leaves.\nDraft two.\n", AI, false),
            ],
        ),
        block("b", &[("Imported line.", IMPORTED, false)]),
        block("c", &[("Locked draft.", AI, true)]),
        block("d", &[("Unattributed.", None, false)]),
        block("e", &[("Free draft.", AI, false)]),
        block("f", &[("  \n", USER, false)]),
    ];
    assert_eq!(
        anchors(&blocks),
        [
            "She never leaves.\n",
            "Imported line.",
            "Locked draft.",
            "Unattributed."
        ]
    );
}

#[test]
fn passages_separated_only_by_blank_lines_are_one_anchor() {
    let blocks = [block(
        "a",
        &[
            ("MARA\n", USER, false),
            ("\n", AI, false),
            ("I know.\n", USER, false),
        ],
    )];
    assert_eq!(anchors(&blocks), ["MARA\n\nI know.\n"]);
}

#[test]
fn text_is_placed_before_between_and_after_whole_user_blocks() {
    let blocks = [
        block("u1", &[("First.\n\n", USER, false)]),
        block("u2", &[("Second.", USER, false)]),
    ];
    let scene = assemble(&blocks, &["\nOpening.\n\n", "  Indented.", "Ending."]);
    assert_eq!(
        texts(&scene),
        [
            "Opening.",
            "First.\n\n",
            "  Indented.",
            "Second.",
            "Ending."
        ]
    );
    assert_eq!(scene.primary().id, generated_block_id(node()));
    let orders: Vec<_> = scene.blocks.iter().map(|b| b.block.sort_order).collect();
    assert_eq!(orders, [0, 1, 2, 3, 4]);
    assert!(!scene.blocks[1].is_rewritten() && !scene.blocks[3].is_rewritten());
    let ids: BTreeSet<_> = scene.blocks.iter().map(|b| &b.block.id).collect();
    assert_eq!(ids.len(), 5);
}

#[test]
fn an_empty_gap_creates_nothing_and_an_empty_scene_is_refused() {
    let blocks = [block("u1", &[("First.", USER, false)])];
    assert_eq!(
        texts(&assemble(&blocks, &["", "Ending."])),
        ["First.", "Ending."]
    );
    let layout = SceneLayout::read(&blocks).unwrap();
    for gaps in [vec!["".to_string(), " \n".into()], vec!["one".into()]] {
        assert!(layout.assemble(node(), &gaps, WRITE).is_err());
    }
}

#[test]
fn a_draft_edited_in_place_is_rewritten_around_the_edit() {
    let blocks = [block(
        "a",
        &[
            ("Draft one.\n\n", AI, false),
            ("Mine — 雨.\n", USER, false),
            ("\nDraft two.\n", AI, false),
        ],
    )];
    let scene = assemble(&blocks, &["New one.", "New two."]);
    assert_eq!(texts(&scene), ["New one.\n\nMine — 雨.\n\nNew two.\n"]);
    let spans = &scene.blocks[0].spans;
    let owners: Vec<_> = spans
        .iter()
        .map(|span| {
            (
                &scene.blocks[0].block.text[span.start_byte as usize..span.end_byte as usize],
                span.provenance.clone(),
            )
        })
        .collect();
    assert_eq!(
        owners,
        [
            ("New one.\n\n", ScriptSpanProvenance::AiGenerated),
            ("Mine — 雨.\n", ScriptSpanProvenance::UserEdited),
            ("\nNew two.\n", ScriptSpanProvenance::AiGenerated),
        ]
    );
    assert_eq!(spans[1].id, blocks[0].spans[1].id);
}

#[test]
fn emptied_gaps_inside_a_block_keep_passages_on_separate_lines() {
    let blocks = [block(
        "a",
        &[
            ("One.\n", USER, false),
            ("Draft.\n", AI, false),
            ("Two.\n", USER, false),
            ("Draft.\n", AI, false),
        ],
    )];
    let scene = assemble(&blocks, &["Opening.", "", ""]);
    assert_eq!(texts(&scene), ["Opening.", "One.\nTwo.\n"]);
}

#[test]
fn repeated_generation_replaces_old_drafts_instead_of_adding_to_them() {
    let blocks = [
        block("ai1", &[("Old one.", AI, false)]),
        block("ai2", &[("Old two.", AI, false)]),
        block("u", &[("Mine.", USER, false)]),
        block("ai3", &[("Old three.", AI, false)]),
    ];
    let scene = assemble(&blocks, &["New.", ""]);
    assert_eq!(texts(&scene), ["New.", "Mine."]);
    let removed: Vec<_> = scene.removed.iter().map(|b| b.block.id.as_str()).collect();
    assert_eq!(removed, ["ai2", "ai3"]);
    assert_eq!(scene.primary().id.as_str(), "ai1");
}

#[test]
fn a_scene_without_the_writers_text_is_stored_exactly_as_returned() {
    let scene = assemble(&[], &["\n  Raw.\n\n"]);
    assert_eq!(texts(&scene), ["\n  Raw.\n\n"]);
    assert_eq!(scene.primary().id, generated_block_id(node()));
}

#[test]
fn a_locked_draft_keeps_its_text_span_and_block() {
    let blocks = [block(
        "a",
        &[
            ("Draft. ", AI, false),
            ("Keep", AI, true),
            (" this.\nMore.\n", AI, false),
        ],
    )];
    let scene = assemble(&blocks, &["Before.", "After."]);
    assert_eq!(texts(&scene), ["Before.", "Draft. Keep this.\nAfter.\n"]);
    let kept = &scene.blocks[1];
    let span = kept
        .spans
        .iter()
        .find(|s| s.id == blocks[0].spans[1].id)
        .unwrap();
    assert_eq!(
        &kept.block.text[span.start_byte as usize..span.end_byte as usize],
        "Keep"
    );
}

/// Exhaustive over short scenes: whatever the mix of owners, the writer's text
/// survives once, in order, and generating again is stable.
#[test]
fn every_small_mix_of_owners_preserves_the_writers_text() {
    let owners = [AI, USER, IMPORTED, None];
    let shapes = ["Line.\n", "Half ", "\n", "Tail."];
    for code in 0..(owners.len() * shapes.len()).pow(3) {
        let mut parts = Vec::new();
        let mut rest = code;
        for _ in 0..3 {
            let owner = owners[rest % owners.len()].clone();
            rest /= owners.len();
            let shape = shapes[rest % shapes.len()];
            rest /= shapes.len();
            parts.push((shape, owner, false));
        }
        for blocks in [
            vec![block("a", &parts)],
            vec![block("a", &parts[..1]), block("b", &parts[1..])],
        ] {
            let layout = SceneLayout::read(&blocks).unwrap();
            let count = layout.receipt().unwrap().anchors.len();
            let gaps: Vec<String> = (0..=count).map(|gap| format!("New {gap}.")).collect();
            let scene = layout.assemble(node(), &gaps, WRITE).unwrap();
            let text = scene.text();
            let mut from = 0;
            for (index, gap) in gaps.iter().enumerate() {
                from += text[from..].find(gap.as_str()).unwrap() + gap.len();
                if let Some(anchor) = layout.anchors.get(index) {
                    let words = anchor.text.trim();
                    from += text[from..].find(words).unwrap() + words.len();
                }
            }
            let saved: Vec<_> = scene
                .blocks
                .iter()
                .map(|b| ScriptBlockProjection {
                    block: b.block.clone(),
                    revision_event_id: Some(revision(&blocks[0]).unwrap()),
                    spans: b.spans.clone(),
                    locks: Vec::new(),
                })
                .collect();
            let again = SceneLayout::read(&saved).unwrap();
            assert_eq!(again.anchors.len(), count, "{parts:?}");
            let repeated = again.assemble(node(), &gaps, WRITE).unwrap();
            assert_eq!(repeated.text(), text, "{parts:?}");
        }
    }
}
