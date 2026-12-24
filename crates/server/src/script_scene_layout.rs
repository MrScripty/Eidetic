//! A target scene seen as the writer's passages with gaps between them, and
//! the assembly of AI gap text around those passages.
//!
//! The writer's words never pass through the model on their way back to
//! storage: assembly copies them from the saved blocks, so an accepted
//! generation cannot reword, drop, repeat or reorder them.
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use eidetic_core::contracts::{
    ScriptAnchor, ScriptBlock, ScriptBlockId, ScriptBlockKind, ScriptBlockProjection,
    ScriptGenerationScene, ScriptSceneBlockReceipt, ScriptSegmentId, ScriptSpan, ScriptSpanId,
    ScriptSpanProvenance,
};
use eidetic_core::timeline::node::NodeId;

use crate::history_store::HistoryStoreError;
use crate::script_span_ownership::{OwnedText, Piece, owned_text, spans_for_pieces};

pub(crate) fn segment_id(node: NodeId) -> ScriptSegmentId {
    ScriptSegmentId::new(format!("script.segment.{}", node.0)).expect("nonempty segment id")
}

pub(crate) fn generated_block_id(node: NodeId) -> ScriptBlockId {
    ScriptBlockId::new(format!("script.block.{}.generated", node.0)).expect("nonempty block id")
}

/// Text the AI may replace. `whole` marks a block with nothing to keep.
struct Region {
    block: usize,
    range: Range<usize>,
    whole: bool,
}

pub(crate) struct SceneLayout<'a> {
    blocks: &'a [ScriptBlockProjection],
    anchors: Vec<ScriptAnchor>,
    /// Block index of each anchor.
    anchor_blocks: Vec<usize>,
    /// One entry per gap; always one more than there are anchors.
    gaps: Vec<Vec<Region>>,
}

/// One block of the assembled scene, in script order.
pub(crate) struct AssembledBlock<'a> {
    pub before: Option<&'a ScriptBlockProjection>,
    pub block: ScriptBlock,
    pub spans: Vec<ScriptSpan>,
}

impl AssembledBlock<'_> {
    /// Text, type or ownership changed. A new position alone is not a rewrite,
    /// so the writer's block revisions stay valid for edits in progress.
    pub(crate) fn is_rewritten(&self) -> bool {
        self.before.is_none_or(|before| {
            before.block.text != self.block.text
                || before.block.block_kind != self.block.block_kind
                || before.spans != self.spans
        })
    }
}

pub(crate) struct AssembledScene<'a> {
    pub blocks: Vec<AssembledBlock<'a>>,
    pub removed: Vec<&'a ScriptBlockProjection>,
    primary: usize,
}

impl AssembledScene<'_> {
    /// The first block that received AI text; generation lineage names it.
    pub(crate) fn primary(&self) -> &ScriptBlock {
        &self.blocks[self.primary].block
    }

    #[cfg(test)]
    pub(crate) fn text(&self) -> String {
        self.blocks
            .iter()
            .map(|block| block.block.text.trim_end())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

impl<'a> SceneLayout<'a> {
    /// `blocks` are the live blocks of one segment in script order.
    pub(crate) fn read(blocks: &'a [ScriptBlockProjection]) -> Result<Self, HistoryStoreError> {
        let mut layout = Self {
            blocks,
            anchors: Vec::new(),
            anchor_blocks: Vec::new(),
            gaps: vec![Vec::new()],
        };
        for (index, block) in blocks.iter().enumerate() {
            let text = block.block.text.as_str();
            let whole = Region {
                block: index,
                range: 0..text.len(),
                whole: true,
            };
            if text.trim().is_empty() {
                // An emptied block has no words to keep, unless it is locked.
                if block.locks.is_empty() {
                    layout.open_gap().push(whole);
                }
                continue;
            }
            let anchors = anchor_ranges(text, &owned_text(block)?);
            if anchors.is_empty() {
                layout.open_gap().push(whole);
                continue;
            }
            let mut start = 0;
            for range in anchors {
                layout.add_region(index, start..range.start);
                start = range.end;
                layout.anchors.push(ScriptAnchor {
                    block_id: block.block.id.clone(),
                    revision_event_id: revision(block)?,
                    block_kind: block.block.block_kind.clone(),
                    start_byte: to_u32(range.start)?,
                    end_byte: to_u32(range.end)?,
                    text: text[range].into(),
                });
                layout.anchor_blocks.push(index);
                layout.gaps.push(Vec::new());
            }
            layout.add_region(index, start..text.len());
        }
        Ok(layout)
    }

    fn open_gap(&mut self) -> &mut Vec<Region> {
        self.gaps.last_mut().expect("a scene always has a gap")
    }

    fn add_region(&mut self, block: usize, range: Range<usize>) {
        if !self.blocks[block].block.text[range.clone()]
            .trim()
            .is_empty()
        {
            self.open_gap().push(Region {
                block,
                range,
                whole: false,
            });
        }
    }

    pub(crate) fn receipt(&self) -> Result<ScriptGenerationScene, HistoryStoreError> {
        Ok(ScriptGenerationScene {
            blocks: self
                .blocks
                .iter()
                .map(|block| {
                    Ok(ScriptSceneBlockReceipt {
                        block_id: block.block.id.clone(),
                        revision_event_id: revision(block)?,
                        lock_ids: block.locks.iter().map(|lock| lock.id.clone()).collect(),
                    })
                })
                .collect::<Result<_, HistoryStoreError>>()?,
            anchors: self.anchors.clone(),
        })
    }

    /// Put one text in each gap. All other AI text in the scene is replaced, so
    /// repeated generation never accumulates drafts. Deterministic for the same
    /// saved scene, gap texts and `write_id`.
    pub(crate) fn assemble(
        &self,
        node: NodeId,
        gap_texts: &[String],
        write_id: uuid::Uuid,
    ) -> Result<AssembledScene<'a>, HistoryStoreError> {
        if gap_texts.len() != self.gaps.len() {
            return Err(invalid("generated text does not match the scene's gaps"));
        }
        // Replacement text by block, and new blocks by the index they precede.
        let mut partial: BTreeMap<usize, Vec<(Range<usize>, String)>> = BTreeMap::new();
        let mut whole: BTreeMap<usize, Option<String>> = BTreeMap::new();
        let mut inserted: BTreeMap<usize, (usize, String)> = BTreeMap::new();
        for (gap, (regions, text)) in self.gaps.iter().zip(gap_texts).enumerate() {
            let text = if self.anchors.is_empty() {
                text.clone()
            } else {
                without_outer_blank_lines(text).to_owned()
            };
            let mut text = (!text.trim().is_empty()).then_some(text);
            if regions.is_empty()
                && let Some(text) = text.take()
            {
                let at = self
                    .anchor_blocks
                    .get(gap)
                    .copied()
                    .unwrap_or(self.blocks.len());
                inserted.insert(at, (gap, text));
            }
            for region in regions {
                let text = text.take();
                if region.whole {
                    whole.insert(region.block, text);
                } else {
                    let replacement = self.fit_region(region, text.as_deref());
                    partial
                        .entry(region.block)
                        .or_default()
                        .push((region.range.clone(), replacement));
                }
            }
        }

        let mut generated_id = Some(generated_block_id(node))
            .filter(|id| !self.blocks.iter().any(|block| block.block.id == *id));
        let mut scene = AssembledScene {
            blocks: Vec::new(),
            removed: Vec::new(),
            primary: usize::MAX,
        };
        let segment = segment_id(node);
        for index in 0..=self.blocks.len() {
            if let Some((gap, text)) = inserted.remove(&index) {
                let id = match generated_id.take() {
                    Some(id) => id,
                    None => ScriptBlockId::new(format!("script.block.{write_id}.gap.{}", gap + 1))
                        .map_err(|error| invalid(&error.to_string()))?,
                };
                scene.primary = scene.primary.min(scene.blocks.len());
                scene
                    .blocks
                    .push(ai_block(None, id, segment.clone(), text)?);
            }
            let Some(before) = self.blocks.get(index) else {
                continue;
            };
            match (whole.remove(&index), partial.remove(&index)) {
                (Some(Some(text)), _) => {
                    scene.primary = scene.primary.min(scene.blocks.len());
                    let id = before.block.id.clone();
                    scene
                        .blocks
                        .push(ai_block(Some(before), id, segment.clone(), text)?);
                }
                (Some(None), _) if !before.block.text.trim().is_empty() => {
                    scene.removed.push(before);
                }
                (_, Some(edits)) => {
                    if edits.iter().any(|(_, text)| !text.trim().is_empty()) {
                        scene.primary = scene.primary.min(scene.blocks.len());
                    }
                    scene.blocks.push(rewrite_block(before, &edits, write_id)?);
                }
                _ => scene.blocks.push(AssembledBlock {
                    before: Some(before),
                    block: before.block.clone(),
                    spans: before.spans.clone(),
                }),
            }
        }
        if scene.primary == usize::MAX {
            return Err(invalid("the AI added no new text to this scene"));
        }
        for (order, block) in scene.blocks.iter_mut().enumerate() {
            block.block.sort_order = to_u32(order)?;
        }
        self.require_preserved(&scene)?;
        Ok(scene)
    }

    /// Keep the blank lines around the replaced draft, so the writer's
    /// paragraph breaks do not move. They are outside every anchor.
    fn fit_region(&self, region: &Region, text: Option<&str>) -> String {
        let block = self.blocks[region.block].block.text.as_str();
        let old = &block[region.range.clone()];
        let lead = &old[..old.len() - trim_leading_blank_lines(old).len()];
        let trail = &old[old.trim_end().len()..];
        match text {
            Some(text) => format!("{lead}{text}{trail}"),
            None if region.range.start == 0 || region.range.end == block.len() => String::new(),
            None if !lead.is_empty() => lead.to_owned(),
            None => trail
                .strip_prefix("\r\n")
                .or_else(|| trail.strip_prefix('\n'))
                .unwrap_or(trail)
                .to_owned(),
        }
    }

    /// Independent check of the finished scene: everything the writer owns is
    /// still there exactly, once, in order, with its identity and locks.
    fn require_preserved(&self, scene: &AssembledScene<'_>) -> Result<(), HistoryStoreError> {
        let after = scene
            .blocks
            .iter()
            .map(|block| ScriptBlockProjection {
                block: block.block.clone(),
                revision_event_id: None,
                spans: block.spans.clone(),
                locks: block
                    .before
                    .map(|before| before.locks.clone())
                    .unwrap_or_default(),
            })
            .collect::<Vec<_>>();
        let expected = writer_owned(self.blocks)?;
        let actual = writer_owned(&after)?;
        let same = |(old, new): (&WriterText, &WriterText)| {
            (&old.block_id, &old.text, &old.provenance, old.locked)
                == (&new.block_id, &new.text, &new.provenance, new.locked)
                && (old.span_id.is_none() || old.span_id == new.span_id)
        };
        if expected.len() != actual.len() || !expected.iter().zip(&actual).all(same) {
            return Err(invalid(
                "assembled scene would change text the writer owns; nothing was saved",
            ));
        }
        Ok(())
    }
}

struct WriterText {
    block_id: ScriptBlockId,
    text: String,
    provenance: Option<ScriptSpanProvenance>,
    /// Absent where the text has no span, or is the rest of a span that an
    /// overlapping lock already divides.
    span_id: Option<ScriptSpanId>,
    locked: bool,
}

fn writer_owned(blocks: &[ScriptBlockProjection]) -> Result<Vec<WriterText>, HistoryStoreError> {
    let mut result = Vec::new();
    let mut seen = BTreeSet::new();
    for block in blocks {
        for owned in owned_text(block)? {
            let text = &block.block.text[owned.range.clone()];
            if owned.is_writer_owned() && (owned.locked || !text.trim().is_empty()) {
                result.push(WriterText {
                    block_id: block.block.id.clone(),
                    text: text.into(),
                    provenance: owned.provenance,
                    span_id: owned.span_id.filter(|id| seen.insert(id.clone())),
                    locked: owned.locked,
                });
            }
        }
    }
    Ok(result)
}

/// The writer's text widened to whole lines, because an AI cannot sensibly
/// write half a line. Passages separated only by blank lines are one anchor.
fn anchor_ranges(text: &str, owned: &[OwnedText]) -> Vec<Range<usize>> {
    let mut anchors: Vec<Range<usize>> = Vec::new();
    for part in owned.iter().filter(|part| part.is_writer_owned()) {
        if !part.locked && text[part.range.clone()].trim().is_empty() {
            continue;
        }
        let start = text[..part.range.start]
            .rfind('\n')
            .map_or(0, |newline| newline + 1);
        let end = if text[..part.range.end].ends_with('\n') {
            part.range.end
        } else {
            text[part.range.end..]
                .find('\n')
                .map_or(text.len(), |newline| part.range.end + newline + 1)
        };
        match anchors.last_mut() {
            Some(last) if start <= last.end || text[last.end..start].trim().is_empty() => {
                last.end = last.end.max(end);
            }
            _ => anchors.push(start..end),
        }
    }
    anchors
}

fn rewrite_block<'a>(
    before: &'a ScriptBlockProjection,
    edits: &[(Range<usize>, String)],
    write_id: uuid::Uuid,
) -> Result<AssembledBlock<'a>, HistoryStoreError> {
    let owned = owned_text(before)?;
    let old = before.block.text.as_str();
    let mut text = String::new();
    let mut pieces = Vec::new();
    let keep = |text: &mut String, pieces: &mut Vec<Piece>, range: Range<usize>| {
        for part in &owned {
            let start = part.range.start.max(range.start);
            let end = part.range.end.min(range.end);
            if start < end {
                pieces.push(Piece::retained(part, end - start));
            }
        }
        text.push_str(&old[range]);
    };
    let mut start = 0;
    for (range, replacement) in edits {
        keep(&mut text, &mut pieces, start..range.start);
        let replaced = owned
            .iter()
            .find(|part| part.range.end > range.start && !part.is_writer_owned())
            .and_then(|part| part.span_id.clone());
        pieces.push(Piece::new(
            replacement.len(),
            ScriptSpanProvenance::AiGenerated,
            replaced,
        ));
        text.push_str(replacement);
        start = range.end;
    }
    keep(&mut text, &mut pieces, start..old.len());
    Ok(AssembledBlock {
        before: Some(before),
        spans: spans_for_pieces(&before.block.id, pieces, write_id)?,
        block: ScriptBlock {
            text,
            ..before.block.clone()
        },
    })
}

fn ai_block(
    before: Option<&ScriptBlockProjection>,
    id: ScriptBlockId,
    segment_id: ScriptSegmentId,
    text: String,
) -> Result<AssembledBlock<'_>, HistoryStoreError> {
    let block = ScriptBlock {
        id,
        segment_id,
        block_kind: ScriptBlockKind::Action,
        text,
        sort_order: 0,
    };
    let span = crate::script_document_command::generated_span_for_block(
        &block,
        ScriptSpanProvenance::AiGenerated,
    )
    .map_err(|error| invalid(&error.to_string()))?;
    Ok(AssembledBlock {
        before,
        block,
        spans: vec![span],
    })
}

/// Surrounding blank lines belong to the layout, not to the AI. The first
/// line's indentation is kept.
pub(crate) fn without_outer_blank_lines(text: &str) -> &str {
    trim_leading_blank_lines(text).trim_end()
}

fn trim_leading_blank_lines(text: &str) -> &str {
    let mut rest = text;
    while let Some(newline) = rest.find('\n') {
        if !rest[..newline].trim().is_empty() {
            break;
        }
        rest = &rest[newline + 1..];
    }
    rest
}

fn revision(
    block: &ScriptBlockProjection,
) -> Result<eidetic_core::contracts::ChangeEventId, HistoryStoreError> {
    block
        .revision_event_id
        .ok_or_else(|| invalid("saved screenplay block has no revision"))
}

fn to_u32(value: usize) -> Result<u32, HistoryStoreError> {
    u32::try_from(value).map_err(|_| invalid("screenplay scene is too large"))
}

fn invalid(message: &str) -> HistoryStoreError {
    HistoryStoreError::InvalidValue(message.into())
}

#[cfg(test)]
#[path = "script_scene_layout_tests.rs"]
mod tests;
