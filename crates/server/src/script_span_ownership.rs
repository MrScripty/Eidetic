//! Who wrote each byte of a saved screenplay block, and how that survives a
//! rewrite. Spans are the only authority; this module never guesses authorship.
use std::ops::Range;

use eidetic_core::contracts::{
    ChangeEventId, FieldDelta, FieldValue, ObjectKind, ObjectRevision, RevisionOperation,
    ScriptBlockId, ScriptBlockProjection, ScriptSpan, ScriptSpanId, ScriptSpanProvenance,
};
use rusqlite::Transaction;

use crate::history_store::HistoryStoreError;
use crate::{script_document_command, script_segment_replace, script_store, script_store_codec};

/// A stretch of block text with a single owner. `provenance` is `None` where no
/// span covers the text, so its author is unknown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OwnedText {
    pub range: Range<usize>,
    pub provenance: Option<ScriptSpanProvenance>,
    pub span_id: Option<ScriptSpanId>,
    pub locked: bool,
}

impl OwnedText {
    /// Only text recorded as machine output may be replaced without asking.
    /// `Imported` belongs to the writer: it is a script they brought in, and
    /// nothing records an AI as its author. Unattributed text is kept for the
    /// same reason. A lock protects any text, including AI text.
    pub(crate) fn is_writer_owned(&self) -> bool {
        self.locked
            || !matches!(
                self.provenance,
                Some(ScriptSpanProvenance::AiGenerated | ScriptSpanProvenance::System)
            )
    }
}

/// Split a block into contiguous single-owner stretches covering all its text.
/// Overlapping spans resolve to the more protected owner.
pub(crate) fn owned_text(
    block: &ScriptBlockProjection,
) -> Result<Vec<OwnedText>, HistoryStoreError> {
    let text = &block.block.text;
    let mut spans = Vec::new();
    let mut cuts = vec![0, text.len()];
    for span in &block.spans {
        let range = span.start_byte as usize..span.end_byte as usize;
        if text.get(range.clone()).is_none() {
            return Err(HistoryStoreError::InvalidValue(format!(
                "script span range is invalid for its block text: {}",
                span.id.as_str()
            )));
        }
        cuts.extend([range.start, range.end]);
        let locked = block.locks.iter().any(|lock| lock.span_id == span.id);
        spans.push((span, range, locked));
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut owned: Vec<OwnedText> = Vec::new();
    for cut in cuts.windows(2) {
        let owner = spans
            .iter()
            .filter(|(_, range, _)| range.start <= cut[0] && cut[1] <= range.end)
            .max_by_key(|(span, _, locked)| (*locked, protection(&span.provenance)));
        let span_id = owner.map(|(span, ..)| span.id.clone());
        match owned.last_mut() {
            Some(last) if last.span_id == span_id => last.range.end = cut[1],
            _ => owned.push(OwnedText {
                range: cut[0]..cut[1],
                provenance: owner.map(|(span, ..)| span.provenance.clone()),
                span_id,
                locked: owner.is_some_and(|(.., locked)| *locked),
            }),
        }
    }
    Ok(owned)
}

fn protection(provenance: &ScriptSpanProvenance) -> u8 {
    match provenance {
        ScriptSpanProvenance::AiGenerated => 0,
        ScriptSpanProvenance::System => 1,
        ScriptSpanProvenance::Imported => 2,
        ScriptSpanProvenance::UserEdited => 3,
    }
}

/// Text placed in a rewritten block, before span identities are settled.
#[derive(Debug, Clone)]
pub(crate) struct Piece {
    pub len: usize,
    pub provenance: Option<ScriptSpanProvenance>,
    /// The span this text came from, or the replaced span it may take over.
    pub span_id: Option<ScriptSpanId>,
    /// Carried over unchanged, so it has first claim on `span_id`.
    pub retained: bool,
    pub locked: bool,
}

impl Piece {
    pub(crate) fn retained(owned: &OwnedText, len: usize) -> Self {
        Self {
            len,
            provenance: owned.provenance.clone(),
            span_id: owned.span_id.clone(),
            retained: true,
            locked: owned.locked,
        }
    }

    pub(crate) fn new(
        len: usize,
        provenance: ScriptSpanProvenance,
        replaces: Option<ScriptSpanId>,
    ) -> Self {
        Self {
            len,
            provenance: Some(provenance),
            span_id: replaces,
            retained: false,
            locked: false,
        }
    }
}

/// Turn contiguous pieces into spans. Retained text keeps its span identity;
/// `write_id` makes identities for text that has none.
pub(crate) fn spans_for_pieces(
    block_id: &ScriptBlockId,
    pieces: Vec<Piece>,
    write_id: uuid::Uuid,
) -> Result<Vec<ScriptSpan>, HistoryStoreError> {
    let mut merged: Vec<Piece> = Vec::new();
    for piece in pieces.into_iter().filter(|piece| piece.len > 0) {
        if let Some(last) = merged.last_mut()
            && !last.locked
            && !piece.locked
            && last.provenance == piece.provenance
            && (last.span_id == piece.span_id || !last.retained || !piece.retained)
        {
            last.len += piece.len;
            if !last.retained && (piece.retained || last.span_id.is_none()) {
                last.span_id = piece.span_id;
            }
            last.retained |= piece.retained;
            continue;
        }
        merged.push(piece);
    }

    // Locked text claims its identity first, then other retained text.
    let mut order: Vec<usize> = (0..merged.len()).collect();
    order.sort_by_key(|index| (!merged[*index].locked, !merged[*index].retained, *index));
    let mut claimed = std::collections::BTreeSet::new();
    for (serial, index) in order.into_iter().enumerate() {
        let piece = &mut merged[index];
        if piece.provenance.is_none() {
            continue;
        }
        let kept = piece.span_id.take().filter(|id| !claimed.contains(id));
        let id = match kept {
            Some(id) => id,
            None => ScriptSpanId::new(format!("{}.span.{write_id}.{serial}", block_id.as_str()))
                .map_err(invalid)?,
        };
        claimed.insert(id.clone());
        piece.span_id = Some(id);
    }

    let mut start = 0;
    let mut spans = Vec::new();
    for piece in merged {
        let end = start + piece.len;
        if let (Some(provenance), Some(id)) = (piece.provenance, piece.span_id) {
            spans.push(ScriptSpan {
                id,
                block_id: block_id.clone(),
                start_byte: u32::try_from(start).map_err(invalid)?,
                end_byte: u32::try_from(end).map_err(invalid)?,
                provenance,
            });
        }
        start = end;
    }
    Ok(spans)
}

/// Spans for a block whose text becomes `text`: lines that are unchanged keep
/// their owner, and new or changed lines belong to `changed`.
///
/// A line is the unit because half a rewritten sentence is not a passage anyone
/// wrote. Callers check locks first; locked spans stay at their byte range.
pub(crate) fn respan(
    before: &ScriptBlockProjection,
    text: &str,
    changed: ScriptSpanProvenance,
    write_id: uuid::Uuid,
) -> Result<Vec<ScriptSpan>, HistoryStoreError> {
    let block_id = &before.block.id;
    if text.is_empty() {
        return Ok(vec![ScriptSpan {
            id: match before.spans.first() {
                Some(span) => span.id.clone(),
                None => ScriptSpanId::new(format!("{}.span.main", block_id.as_str()))
                    .map_err(invalid)?,
            },
            block_id: block_id.clone(),
            start_byte: 0,
            end_byte: 0,
            provenance: changed,
        }]);
    }
    let owned = owned_text(before)?;
    let old_lines = lines(&before.block.text);
    let new_lines = lines(text);
    let mut pieces = Vec::new();
    let mut next_old = 0;
    for (new_line, matched) in new_lines.iter().zip(match_lines(
        &before.block.text,
        &old_lines,
        text,
        &new_lines,
    )) {
        if let Some(old) = matched {
            pieces.extend(copy_line(
                &owned,
                &old_lines[old],
                content_len(&before.block.text, &old_lines[old]),
                new_line.len(),
            ));
            next_old = old + 1;
        } else {
            let replaces = old_lines
                .get(next_old)
                .and_then(|line| owned.iter().find(|part| part.range.end > line.start))
                .and_then(|part| part.span_id.clone());
            pieces.push(Piece::new(new_line.len(), changed.clone(), replaces));
        }
    }
    for locked in owned.iter().filter(|part| part.locked) {
        pieces = overlay(pieces, locked);
    }
    spans_for_pieces(block_id, pieces, write_id)
}

fn lines(text: &str) -> Vec<Range<usize>> {
    let mut start = 0;
    text.split_inclusive('\n')
        .map(|line| {
            let range = start..start + line.len();
            start = range.end;
            range
        })
        .collect()
}

fn content_len(text: &str, line: &Range<usize>) -> usize {
    text[line.clone()].trim_end_matches(['\r', '\n']).len()
}

/// Longest common subsequence of lines, ignoring line endings. Returns the old
/// line each new line came from.
fn match_lines(
    old_text: &str,
    old: &[Range<usize>],
    new_text: &str,
    new: &[Range<usize>],
) -> Vec<Option<usize>> {
    // Beyond this table size every line between the common ends counts as
    // changed. The cost of that is attribution, never text.
    const MAX_CELLS: usize = 4_000_000;
    let old_at = |index: usize| &old_text[old[index].start..][..content_len(old_text, &old[index])];
    let new_at = |index: usize| &new_text[new[index].start..][..content_len(new_text, &new[index])];

    let mut matched = vec![None; new.len()];
    let shorter = old.len().min(new.len());
    let head = (0..shorter)
        .take_while(|index| old_at(*index) == new_at(*index))
        .count();
    let tail = (0..shorter - head)
        .take_while(|index| old_at(old.len() - 1 - index) == new_at(new.len() - 1 - index))
        .count();
    for (index, slot) in matched.iter_mut().enumerate().take(head) {
        *slot = Some(index);
    }
    for index in 0..tail {
        matched[new.len() - 1 - index] = Some(old.len() - 1 - index);
    }
    let rows = old.len() - head - tail;
    let columns = new.len() - head - tail;
    if (rows + 1).saturating_mul(columns + 1) > MAX_CELLS {
        return matched;
    }
    let width = columns + 1;
    let mut common = vec![0u32; (rows + 1) * width];
    for row in (0..rows).rev() {
        for column in (0..columns).rev() {
            common[row * width + column] = if old_at(head + row) == new_at(head + column) {
                common[(row + 1) * width + column + 1] + 1
            } else {
                common[(row + 1) * width + column].max(common[row * width + column + 1])
            };
        }
    }
    let (mut row, mut column) = (0, 0);
    while row < rows && column < columns {
        if old_at(head + row) == new_at(head + column) {
            matched[head + column] = Some(head + row);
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

/// Owners of an unchanged line. A changed line ending stays with the line.
fn copy_line(
    owned: &[OwnedText],
    line: &Range<usize>,
    content: usize,
    new_len: usize,
) -> Vec<Piece> {
    let end = line.start + content;
    let mut pieces: Vec<Piece> = owned
        .iter()
        .filter_map(|part| {
            let start = part.range.start.max(line.start);
            let stop = part.range.end.min(end);
            (start < stop).then(|| Piece::retained(part, stop - start))
        })
        .collect();
    let ending = new_len - content;
    match pieces.last_mut() {
        Some(last) if !last.locked => last.len += ending,
        Some(last) => {
            let mut rest = last.clone();
            rest.len = ending;
            rest.locked = false;
            pieces.push(rest);
        }
        None => pieces.extend(
            owned
                .iter()
                .find(|part| part.range.contains(&line.start))
                .map(|part| Piece::retained(part, ending)),
        ),
    }
    // Lock custody is byte-exact and is laid over the finished pieces.
    for piece in &mut pieces {
        piece.locked = false;
    }
    pieces
}

fn overlay(pieces: Vec<Piece>, locked: &OwnedText) -> Vec<Piece> {
    let mut result = Vec::new();
    let mut start = 0;
    let mut placed = false;
    for piece in pieces {
        let end = start + piece.len;
        let before = locked.range.start.clamp(start, end) - start;
        let after = end - locked.range.end.clamp(start, end);
        if before > 0 {
            result.push(Piece {
                len: before,
                ..piece.clone()
            });
        }
        if !placed && end > locked.range.start {
            result.push(Piece::retained(locked, locked.range.len()));
            placed = true;
        }
        if after > 0 && end > locked.range.end {
            result.push(Piece {
                len: after,
                ..piece
            });
        }
        start = end;
    }
    result
}

/// Sparse history for the spans that actually change, including removed ones.
pub(crate) fn span_revisions(
    before: &[ScriptSpan],
    after: &[ScriptSpan],
    event_id: ChangeEventId,
) -> Vec<ObjectRevision> {
    let mut revisions = Vec::new();
    for span in after.iter().filter(|span| !before.contains(span)) {
        let mut revision = script_document_command::span_revision(span, event_id)
            .with_field(FieldDelta::new(
                "start_byte",
                None,
                Some(FieldValue::Integer(i64::from(span.start_byte))),
            ))
            .with_field(FieldDelta::new(
                "provenance",
                None,
                Some(FieldValue::Text(
                    script_store_codec::encode_span_provenance(&span.provenance).into(),
                )),
            ));
        if !before.iter().any(|old| old.id == span.id) {
            revision.operation = RevisionOperation::Create;
        }
        revisions.push(revision);
    }
    for span in before
        .iter()
        .filter(|old| !after.iter().any(|span| span.id == old.id))
    {
        revisions.push(ObjectRevision::new(
            ObjectKind::ScriptSpan,
            span.id.as_str(),
            event_id,
            RevisionOperation::Delete,
        ));
    }
    revisions
}

/// Make `after` the block's complete span set. Refuses if ownership changed
/// since `before` was read, or if a locked span would be dropped.
pub(crate) fn write_spans_in_transaction(
    tx: &Transaction<'_>,
    block_id: &ScriptBlockId,
    before: &[ScriptSpan],
    after: &[ScriptSpan],
    event_id: ChangeEventId,
) -> Result<(), HistoryStoreError> {
    let locks = script_store::load_locks_for_block(tx, block_id)?;
    if script_store::load_spans(tx, block_id)? != before
        || locks
            .iter()
            .any(|lock| !after.iter().any(|span| span.id == lock.span_id))
    {
        return Err(invalid(
            "script block protection changed; reload before saving",
        ));
    }
    for span in after.iter().filter(|span| !before.contains(span)) {
        script_store::upsert_span_in_transaction(tx, span, event_id)?;
    }
    let retained: Vec<_> = after.iter().map(|span| span.id.clone()).collect();
    script_segment_replace::delete_omitted_block_spans_in_transaction(
        tx, block_id, &retained, event_id,
    )
}

fn invalid(error: impl std::fmt::Display) -> HistoryStoreError {
    HistoryStoreError::InvalidValue(error.to_string())
}

#[cfg(test)]
#[path = "script_span_ownership_tests.rs"]
pub(crate) mod tests;
