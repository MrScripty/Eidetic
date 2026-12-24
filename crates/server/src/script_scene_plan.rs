//! Work out what one editor save changes in a scene, and who wrote each line of
//! the result. This module does no I/O.
//!
//! Authorship is settled per line over the whole scene, not per block. An AI
//! passage is stored as one block; when the writer edits it, the editor sends it
//! back as separate screenplay elements. Lines the writer did not touch must
//! still be recorded as AI text after that.
use std::collections::BTreeSet;

use eidetic_core::contracts::{
    SceneBlockDraft, SceneBlockRef, ScriptBlock, ScriptBlockId, ScriptBlockProjection,
    ScriptSegmentId, ScriptSpan, ScriptSpanId, ScriptSpanProvenance,
};

/// Matching beyond this table size treats every line as rewritten. That can
/// lose attribution, never text.
const MAX_MATCH_CELLS: usize = 4_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlannedBlock {
    pub before: Option<ScriptBlockProjection>,
    pub block: ScriptBlock,
    pub spans: Vec<ScriptSpan>,
    /// Text or type changed. A new position alone is not a rewrite, so work that
    /// depends on the block's revision stays valid.
    pub rewritten: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScenePlan {
    /// The blocks of each target segment, in script order.
    pub scenes: Vec<Vec<PlannedBlock>>,
    pub removed: Vec<ScriptBlockProjection>,
}

/// `targets[0]` is the scene being edited. Further targets receive text that
/// moves out of it; moved blocks get new identities.
pub(crate) fn plan(
    before: &[ScriptBlockProjection],
    expected: &[SceneBlockRef],
    targets: &[(&ScriptSegmentId, &[SceneBlockDraft])],
    write_id: uuid::Uuid,
) -> Result<ScenePlan, String> {
    require_current(before, expected)?;
    let mut scenes = Vec::new();
    let mut serial = 0;
    let mut claimed = BTreeSet::new();
    for (scene, (segment_id, drafts)) in targets.iter().enumerate() {
        let mut blocks = Vec::new();
        // Position zero stays free for a scene that has no AI text yet.
        let keeps_first = drafts
            .first()
            .and_then(|draft| draft.block_id.as_ref())
            .is_some_and(|id| Some(id) == first_at_zero(before));
        let first_order = u32::from(!keeps_first);
        for (index, draft) in drafts.iter().enumerate() {
            if draft.text.trim().is_empty() {
                return Err("screenplay text is required".into());
            }
            let existing = match &draft.block_id {
                Some(_) if scene > 0 => return Err("a new scene needs new blocks".into()),
                Some(id) => Some(
                    before
                        .iter()
                        .find(|block| block.block.id == *id)
                        .filter(|_| claimed.insert(id.clone()))
                        .ok_or("screenplay block is not available in this scene")?,
                ),
                None => None,
            };
            let id = match existing {
                Some(existing) => existing.block.id.clone(),
                None => {
                    serial += 1;
                    ScriptBlockId::new(format!("script.block.{write_id}.user.{serial}"))
                        .map_err(|error| error.to_string())?
                }
            };
            let rewritten = existing.is_none_or(|existing| {
                existing.block.text != draft.text || existing.block.block_kind != draft.block_kind
            });
            if rewritten && existing.is_some_and(|existing| !existing.locks.is_empty()) {
                return Err("locked screenplay text cannot be changed".into());
            }
            blocks.push(PlannedBlock {
                before: existing.cloned(),
                block: ScriptBlock {
                    id,
                    segment_id: (*segment_id).clone(),
                    block_kind: draft.block_kind.clone(),
                    text: draft.text.clone(),
                    sort_order: u32::try_from(index)
                        .ok()
                        .and_then(|index| index.checked_add(first_order))
                        .ok_or("the scene has too many screenplay blocks")?,
                },
                spans: existing
                    .map(|existing| existing.spans.clone())
                    .unwrap_or_default(),
                rewritten,
            });
        }
        scenes.push(blocks);
    }
    let removed: Vec<_> = before
        .iter()
        .filter(|block| !claimed.contains(&block.block.id))
        .cloned()
        .collect();
    if removed.iter().any(|block| !block.locks.is_empty()) {
        return Err("locked screenplay text cannot be moved or removed".into());
    }
    let mut plan = ScenePlan { scenes, removed };
    attribute(before, &mut plan, write_id)?;
    Ok(plan)
}

fn first_at_zero(before: &[ScriptBlockProjection]) -> Option<&ScriptBlockId> {
    before
        .first()
        .filter(|block| block.block.sort_order == 0)
        .map(|block| &block.block.id)
}

fn require_current(
    before: &[ScriptBlockProjection],
    expected: &[SceneBlockRef],
) -> Result<(), String> {
    let same = before.len() == expected.len()
        && before.iter().zip(expected).all(|(block, expected)| {
            block.block.id == expected.block_id
                && block.revision_event_id == Some(expected.revision_event_id)
        });
    if same {
        Ok(())
    } else {
        Err("this scene changed since it was opened; compare it before saving".into())
    }
}

struct SavedLine<'a> {
    text: &'a str,
    owner: ScriptSpanProvenance,
}

/// Give every rewritten block its spans. Blocks that did not change are left out
/// of the comparison, so their identical text cannot lend its author to new text.
fn attribute(
    before: &[ScriptBlockProjection],
    plan: &mut ScenePlan,
    write_id: uuid::Uuid,
) -> Result<(), String> {
    let untouched: BTreeSet<_> = plan
        .scenes
        .iter()
        .flatten()
        .filter(|block| !block.rewritten)
        .map(|block| block.block.id.clone())
        .collect();
    let saved: Vec<SavedLine<'_>> = before
        .iter()
        .filter(|block| !untouched.contains(&block.block.id))
        .flat_map(saved_lines)
        .collect();
    let rewritten: Vec<&mut PlannedBlock> = plan
        .scenes
        .iter_mut()
        .flatten()
        .filter(|block| block.rewritten)
        .collect();
    let texts: Vec<String> = rewritten
        .iter()
        .map(|block| block.block.text.clone())
        .collect();
    let current: Vec<&str> = texts
        .iter()
        .flat_map(|text| text.split_inclusive('\n'))
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let mut owners = match_lines(&saved, &current)
        .into_iter()
        .map(|line| {
            line.map_or(ScriptSpanProvenance::UserEdited, |line| {
                saved[line].owner.clone()
            })
        })
        .collect::<Vec<_>>()
        .into_iter();

    for (planned, text) in rewritten.into_iter().zip(&texts) {
        let mut runs: Vec<(usize, ScriptSpanProvenance)> = Vec::new();
        for line in text.split_inclusive('\n') {
            let owner = if line.trim().is_empty() {
                None
            } else {
                owners.next()
            };
            match (runs.last_mut(), owner) {
                (Some((len, last)), Some(owner)) if *last == owner => *len += line.len(),
                (_, Some(owner)) => runs.push((line.len(), owner)),
                // Blank lines belong to the text before them.
                (Some((len, _)), None) => *len += line.len(),
                (None, None) => runs.push((line.len(), ScriptSpanProvenance::UserEdited)),
            }
        }
        let mut start = 0;
        planned.spans = runs
            .into_iter()
            .enumerate()
            .map(|(index, (len, provenance))| {
                let id = if index == 0 {
                    format!("{}.span.main", planned.block.id.as_str())
                } else {
                    format!("{}.span.{write_id}.{index}", planned.block.id.as_str())
                };
                let end = start + len;
                let span = ScriptSpan {
                    id: ScriptSpanId::new(id).map_err(|error| error.to_string())?,
                    block_id: planned.block.id.clone(),
                    start_byte: byte(start)?,
                    end_byte: byte(end)?,
                    provenance,
                };
                start = end;
                Ok(span)
            })
            .collect::<Result<_, String>>()?;
    }
    Ok(())
}

fn byte(value: usize) -> Result<u32, String> {
    u32::try_from(value).map_err(|_| "screenplay text is too long".into())
}

fn saved_lines(block: &ScriptBlockProjection) -> Vec<SavedLine<'_>> {
    let mut start = 0;
    let mut lines = Vec::new();
    for line in block.block.text.split_inclusive('\n') {
        let end = start + line.len();
        if !line.trim().is_empty() {
            lines.push(SavedLine {
                text: line.trim(),
                owner: line_owner(block, start, end),
            });
        }
        start = end;
    }
    lines
}

/// A line has one owner. If the writer changed any part of it, it is theirs.
/// Text no span covers has no recorded author and is treated the same way.
fn line_owner(block: &ScriptBlockProjection, start: usize, end: usize) -> ScriptSpanProvenance {
    let mut owners = block.spans.iter().filter(|span| {
        (span.start_byte as usize) < end
            && (span.end_byte as usize) > start
            && span.start_byte < span.end_byte
    });
    let Some(first) = owners.next() else {
        return ScriptSpanProvenance::UserEdited;
    };
    if owners.all(|span| span.provenance == first.provenance) {
        first.provenance.clone()
    } else {
        ScriptSpanProvenance::UserEdited
    }
}

/// Longest common subsequence. Returns the saved line behind each current line.
fn match_lines(saved: &[SavedLine<'_>], current: &[&str]) -> Vec<Option<usize>> {
    let mut matched = vec![None; current.len()];
    let width = current.len() + 1;
    if (saved.len() + 1).saturating_mul(width) > MAX_MATCH_CELLS {
        return matched;
    }
    let mut common = vec![0u32; (saved.len() + 1) * width];
    for row in (0..saved.len()).rev() {
        for column in (0..current.len()).rev() {
            common[row * width + column] = if saved[row].text == current[column] {
                common[(row + 1) * width + column + 1] + 1
            } else {
                common[(row + 1) * width + column].max(common[row * width + column + 1])
            };
        }
    }
    let (mut row, mut column) = (0, 0);
    while row < saved.len() && column < current.len() {
        if saved[row].text == current[column] {
            matched[column] = Some(row);
            row += 1;
            column += 1;
        } else if common[(row + 1) * width + column] >= common[row * width + column + 1] {
            row += 1;
        } else {
            column += 1;
        }
    }
    matched
}

#[cfg(test)]
#[path = "script_scene_plan_tests.rs"]
mod tests;
