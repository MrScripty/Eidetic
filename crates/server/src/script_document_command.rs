use eidetic_core::contracts::{
    ChangeEvent, ChangeEventId, ChangeEventKind, CommandEnvelope, CommandId, FieldDelta,
    FieldValue, GenerateScriptBlockCommand, ObjectKind, ObjectRevision, ProjectionEnvelope,
    RevisionOperation, ScriptBlock, ScriptBlockId, ScriptBlockProjection, ScriptDocument,
    ScriptDocumentProjection, ScriptLock, ScriptSegment, ScriptSegmentId, ScriptSegmentStatus,
    ScriptSpan, ScriptSpanId, ScriptSpanProvenance, SetScriptBlockCommand, SetScriptLockCommand,
};
use rusqlite::{Connection, Transaction};

use crate::history_store::{self, HistoryStoreError, RecordChangeOutcome};
use crate::script_scene_layout::{self, SceneLayout};
use crate::{script_segment_replace, script_span_ownership, script_store};

pub(crate) fn apply_set_script_block(
    conn: &mut Connection,
    command: &CommandEnvelope<SetScriptBlockCommand>,
    created_at_ms: u64,
) -> Result<
    (
        RecordChangeOutcome,
        ProjectionEnvelope<ScriptDocumentProjection>,
    ),
    ScriptDocumentCommandError,
> {
    script_store::create_schema(conn)?;
    let write = SceneWrite::whole_block(conn, &command.payload)?;
    apply_scene_write(conn, command, &command.payload, None, write, created_at_ms)
}

pub(crate) fn apply_generated_script_block(
    conn: &mut Connection,
    command: &CommandEnvelope<GenerateScriptBlockCommand>,
    created_at_ms: u64,
) -> Result<
    (
        RecordChangeOutcome,
        ProjectionEnvelope<ScriptDocumentProjection>,
    ),
    ScriptDocumentCommandError,
> {
    script_store::create_schema(conn)?;
    if let Some(outcome) =
        history_store::check_recorded_command(conn, command, "script.generate_block")?
    {
        let projection = script_store::load_document_projection_envelope(
            conn,
            &command.payload.block.document_id,
        )?
        .ok_or_else(|| {
            ScriptDocumentCommandError::InvalidCommand("generated document missing".into())
        })?;
        return Ok((outcome, projection));
    }
    let generation = &command.payload;
    if generation.story.is_some() {
        crate::story_memory::create_schema(conn)?;
        if generation.target_binding.is_none() {
            return Err(ScriptDocumentCommandError::InvalidCommand(
                "a scene's facts need the scene they were written for".into(),
            ));
        }
    }
    let write = match &generation.gap_texts {
        Some(gap_texts) => SceneWrite::around_writer_text(conn, command.id, generation, gap_texts)?,
        None => SceneWrite::whole_block(conn, &generation.block)?,
    };
    apply_scene_write(
        conn,
        command,
        &generation.block,
        Some(generation),
        write,
        created_at_ms,
    )
}

/// Every block one screenplay write changes inside its segment.
struct SceneWrite {
    blocks: Vec<BlockWrite>,
    removed: Vec<ScriptBlockProjection>,
    /// Script order of all live blocks. Absent when the write is limited to one
    /// block and leaves the others where they are.
    order: Option<Vec<ScriptBlockId>>,
}

struct BlockWrite {
    before: Option<ScriptBlockProjection>,
    block: ScriptBlock,
    spans: Vec<ScriptSpan>,
}

impl SceneWrite {
    fn whole_block(
        conn: &Connection,
        payload: &SetScriptBlockCommand,
    ) -> Result<Self, ScriptDocumentCommandError> {
        validate_block_command(payload)?;
        let document = script_store::load_document_projection(conn, &payload.document_id)?;
        validate_locked_spans(document.as_ref(), payload)?;
        let before = document
            .into_iter()
            .flat_map(|document| document.segments)
            .flat_map(|segment| segment.blocks)
            .find(|block| block.block.id == payload.block_id);
        let block = command_block(payload);
        let mut spans = vec![generated_span_for_block(
            &block,
            payload.span_provenance.clone(),
        )?];
        // Locked text was checked above to be unchanged; its lock stays with it.
        if let Some(before) = &before {
            let locked = before.spans.iter().filter(|span| {
                span.id != spans[0].id && before.locks.iter().any(|lock| lock.span_id == span.id)
            });
            let locked: Vec<_> = locked.cloned().collect();
            spans.extend(locked);
        }
        Ok(Self {
            blocks: vec![BlockWrite {
                before,
                block,
                spans,
            }],
            removed: Vec::new(),
            order: None,
        })
    }

    /// The gap texts and the saved scene decide the write. `generation.block`
    /// must agree with the result, so a receipt cannot misstate its output.
    fn around_writer_text(
        conn: &Connection,
        command_id: CommandId,
        generation: &GenerateScriptBlockCommand,
        gap_texts: &[String],
    ) -> Result<Self, ScriptDocumentCommandError> {
        validate_block_command(&generation.block)?;
        let binding = generation.target_binding.as_ref().ok_or_else(|| {
            ScriptDocumentCommandError::InvalidCommand(
                "generated gaps require a captured target scene".into(),
            )
        })?;
        // Gaps only make sense against the scene they were written for. The
        // writer transaction repeats this check before anything is applied.
        crate::script_generation_target::validate_admission(conn, binding)?;
        let node_id = binding.node_id;
        let blocks = script_store::load_blocks(conn, &script_scene_layout::segment_id(node_id))?;
        let scene = SceneLayout::read(&blocks)?.assemble(node_id, gap_texts, command_id.0)?;
        if *scene.primary() != command_block(&generation.block) {
            return Err(ScriptDocumentCommandError::InvalidCommand(
                "generated block does not match the scene assembled from its gaps".into(),
            ));
        }
        // The primary block is written even when the AI repeats its last draft:
        // lineage names it, so it must carry this event's revision.
        let primary = scene.primary().id.clone();
        Ok(Self {
            order: Some(
                scene
                    .blocks
                    .iter()
                    .map(|block| block.block.id.clone())
                    .collect(),
            ),
            removed: scene.removed.into_iter().cloned().collect(),
            blocks: scene
                .blocks
                .into_iter()
                .filter(|block| block.is_rewritten() || block.block.id == primary)
                .map(|block| BlockWrite {
                    before: block.before.cloned(),
                    block: block.block,
                    spans: block.spans,
                })
                .collect(),
        })
    }

    /// Membership and order belong to the segment, so moving the writer's
    /// blocks apart does not touch their own revisions.
    fn segment_fields(&self) -> Vec<FieldDelta> {
        let Some(order) = &self.order else {
            return Vec::new();
        };
        let reference = |id: &ScriptBlockId| {
            Some(FieldValue::ObjectRef {
                kind: ObjectKind::ScriptBlock,
                id: id.as_str().into(),
            })
        };
        let created = self
            .blocks
            .iter()
            .filter(|write| write.before.is_none())
            .map(|write| (&write.block.id, None, reference(&write.block.id)));
        let removed = self
            .removed
            .iter()
            .map(|block| (&block.block.id, reference(&block.block.id), None));
        created
            .chain(removed)
            .map(|(id, old, new)| FieldDelta::new(format!("block.{}", id.as_str()), old, new))
            .chain([FieldDelta::new(
                "block_order",
                None,
                Some(FieldValue::Text(
                    order
                        .iter()
                        .map(ScriptBlockId::as_str)
                        .collect::<Vec<_>>()
                        .join("\n"),
                )),
            )])
            .collect()
    }

    fn revisions(&self, event_id: ChangeEventId) -> Vec<ObjectRevision> {
        let mut revisions = Vec::new();
        for write in &self.blocks {
            let before = write.before.as_ref();
            revisions.push(block_revision(
                &write.block,
                before.map(|block| FieldValue::Text(block.block.text.clone())),
                event_id,
            ));
            revisions.extend(script_span_ownership::span_revisions(
                before.map_or(&[], |block| block.spans.as_slice()),
                &write.spans,
                event_id,
            ));
        }
        for block in &self.removed {
            revisions.push(
                ObjectRevision::new(
                    ObjectKind::ScriptBlock,
                    block.block.id.as_str(),
                    event_id,
                    RevisionOperation::Delete,
                )
                .with_field(FieldDelta::new(
                    "text",
                    Some(FieldValue::Text(block.block.text.clone())),
                    None,
                )),
            );
            revisions.extend(script_span_ownership::span_revisions(
                &block.spans,
                &[],
                event_id,
            ));
        }
        revisions
    }

    fn apply(
        &self,
        tx: &Transaction<'_>,
        segment_id: &ScriptSegmentId,
        event_id: ChangeEventId,
    ) -> Result<(), HistoryStoreError> {
        for write in &self.blocks {
            script_store::upsert_block_in_transaction(tx, &write.block, event_id)?;
            script_span_ownership::write_spans_in_transaction(
                tx,
                &write.block.id,
                write.before.as_ref().map_or(&[], |block| &block.spans),
                &write.spans,
                event_id,
            )?;
        }
        if let Some(order) = &self.order {
            script_segment_replace::delete_omitted_segment_blocks_in_transaction(
                tx, segment_id, order, event_id,
            )?;
            script_store::set_block_order_in_transaction(tx, order)?;
        }
        Ok(())
    }
}

fn apply_scene_write<T: serde::Serialize>(
    conn: &mut Connection,
    command: &CommandEnvelope<T>,
    payload: &SetScriptBlockCommand,
    generation: Option<&GenerateScriptBlockCommand>,
    write: SceneWrite,
    created_at_ms: u64,
) -> Result<
    (
        RecordChangeOutcome,
        ProjectionEnvelope<ScriptDocumentProjection>,
    ),
    ScriptDocumentCommandError,
> {
    let before = script_store::load_document_projection(conn, &payload.document_id)?;
    let document = command_document(payload);
    let segment = command_segment(payload);
    let event = ChangeEvent::new(
        command.id,
        ChangeEventKind::UserEdit,
        format!("set script block {}", payload.block_id.as_str()),
    )
    .with_created_at_ms(created_at_ms);
    let mut segment_revision = segment_revision(&segment, before.as_ref(), event.id);
    for field in write.segment_fields() {
        segment_revision = segment_revision.with_field(field);
    }
    let mut revisions = vec![
        document_revision(&document, before.is_some(), event.id),
        segment_revision,
    ];
    revisions.extend(write.revisions(event.id));

    let dependencies = generation
        .map(|generation| {
            crate::script_generation_lineage::dependencies(
                conn,
                generation,
                event.id,
                created_at_ms,
            )
        })
        .transpose()?
        .unwrap_or_default();
    for dependency in &dependencies {
        revisions.push(crate::semantic_dependency_store::dependency_revision(
            dependency, event.id,
        )?);
    }
    let outcome = history_store::record_change_with(
        conn,
        command,
        if generation.is_some() {
            "script.generate_block"
        } else {
            "script.set_block"
        },
        &event,
        &revisions,
        |tx| {
            if let Some(generation) = generation {
                crate::script_generation_target::validate(tx, generation)?;
                crate::ancestor_notes_lineage::validate_admission(tx, generation)?;
                crate::timeline_title_lineage::validate_admission(tx, generation)?;
                crate::arc_description_applicability::validate_admission(tx, generation)?;
                // Assembled scenes move locked text without changing it; their
                // lock custody is the receipt checked by the target validation.
                if generation.gap_texts.is_none() {
                    let current = script_store::load_document_projection(tx, &payload.document_id)?;
                    validate_locked_spans(current.as_ref(), payload)
                        .map_err(|error| HistoryStoreError::InvalidValue(error.to_string()))?;
                }
            }
            script_store::upsert_document_in_transaction(tx, &document, event.id)?;
            script_store::upsert_segment_in_transaction(tx, &segment, event.id)?;
            write.apply(tx, &segment.id, event.id)?;
            if let Some(generation) = generation {
                crate::script_generation_lineage::record_in_transaction(
                    tx,
                    generation,
                    event.id,
                    &dependencies,
                )?;
                if let Some(target) = &generation.target_binding {
                    crate::timeline_node_store::update_node_content_status(
                        tx,
                        target.node_id,
                        eidetic_core::timeline::node::ContentStatus::HasContent,
                    )?;
                    if let Some(story) = &generation.story {
                        crate::story_memory::plan::save_in_transaction(
                            tx,
                            target.node_id,
                            story,
                            &event,
                            revisions.len(),
                        )?;
                    }
                }
            }
            Ok(())
        },
    )?;
    let projection = script_store::load_document_projection_envelope(conn, &document.id)?
        .ok_or_else(|| {
            ScriptDocumentCommandError::Store(HistoryStoreError::InvalidValue(format!(
                "script document projection missing after block update: {}",
                document.id.as_str()
            )))
        })?;

    Ok((outcome, projection))
}

pub(crate) fn apply_set_script_lock(
    conn: &mut Connection,
    command: &CommandEnvelope<SetScriptLockCommand>,
    created_at_ms: u64,
) -> Result<
    (
        RecordChangeOutcome,
        ProjectionEnvelope<ScriptDocumentProjection>,
    ),
    ScriptDocumentCommandError,
> {
    validate_lock_command(&command.payload)?;
    script_store::create_schema(conn)?;

    if !script_store::span_exists(conn, &command.payload.span_id)? {
        return Err(ScriptDocumentCommandError::InvalidCommand(
            "span_id does not reference an existing script span".to_string(),
        ));
    }
    let document_id = script_store::document_id_for_span(conn, &command.payload.span_id)?
        .ok_or_else(|| {
            ScriptDocumentCommandError::InvalidCommand(
                "span_id does not reference a script document".to_string(),
            )
        })?;
    let lock = command_lock(&command.payload);
    let lock_exists = script_store::lock_exists(conn, &lock.id)?;
    let event = ChangeEvent::new(
        command.id,
        ChangeEventKind::UserEdit,
        format!("set script lock {}", command.payload.lock_id.as_str()),
    )
    .with_created_at_ms(created_at_ms);
    let revisions = vec![lock_revision(&lock, lock_exists, event.id)];

    let outcome = history_store::record_change_with(
        conn,
        command,
        "script.set_lock",
        &event,
        &revisions,
        |tx| {
            script_store::upsert_lock_in_transaction(tx, &lock, event.id)?;
            Ok(())
        },
    )?;
    let projection = script_store::load_document_projection_envelope(conn, &document_id)?
        .ok_or_else(|| {
            ScriptDocumentCommandError::Store(HistoryStoreError::InvalidValue(format!(
                "script document projection missing after lock update: {}",
                document_id.as_str()
            )))
        })?;

    Ok((outcome, projection))
}

pub(crate) fn validate_block_command(
    command: &SetScriptBlockCommand,
) -> Result<(), ScriptDocumentCommandError> {
    if command.document_title.trim().is_empty() {
        return Err(ScriptDocumentCommandError::InvalidCommand(
            "document_title is required".to_string(),
        ));
    }
    if command.segment_start_ms > command.segment_end_ms {
        return Err(ScriptDocumentCommandError::InvalidCommand(
            "segment_start_ms must be <= segment_end_ms".to_string(),
        ));
    }
    if i64::try_from(command.segment_start_ms).is_err()
        || i64::try_from(command.segment_end_ms).is_err()
    {
        return Err(ScriptDocumentCommandError::InvalidCommand(
            "segment time is too large".to_string(),
        ));
    }
    Ok(())
}

fn validate_lock_command(command: &SetScriptLockCommand) -> Result<(), ScriptDocumentCommandError> {
    if command.reason.trim().is_empty() {
        return Err(ScriptDocumentCommandError::InvalidCommand(
            "reason is required".to_string(),
        ));
    }
    Ok(())
}

pub(crate) fn validate_locked_spans(
    before: Option<&ScriptDocumentProjection>,
    command: &SetScriptBlockCommand,
) -> Result<(), ScriptDocumentCommandError> {
    let Some(projection) = before else {
        return Ok(());
    };
    let Some(block) = projection
        .segments
        .iter()
        .flat_map(|segment| segment.blocks.iter())
        .find(|block| block.block.id == command.block_id)
    else {
        return Ok(());
    };

    for lock in &block.locks {
        let span = block
            .spans
            .iter()
            .find(|span| span.id == lock.span_id)
            .ok_or_else(|| {
                ScriptDocumentCommandError::Store(HistoryStoreError::InvalidValue(format!(
                    "script lock {} references missing span {}",
                    lock.id.as_str(),
                    lock.span_id.as_str()
                )))
            })?;
        let start = usize::try_from(span.start_byte).map_err(|_| {
            ScriptDocumentCommandError::Store(HistoryStoreError::InvalidValue(
                "script span start_byte is too large".to_string(),
            ))
        })?;
        let end = usize::try_from(span.end_byte).map_err(|_| {
            ScriptDocumentCommandError::Store(HistoryStoreError::InvalidValue(
                "script span end_byte is too large".to_string(),
            ))
        })?;
        let before_text = block.block.text.get(start..end).ok_or_else(|| {
            ScriptDocumentCommandError::Store(HistoryStoreError::InvalidValue(
                "script locked span range is invalid for existing block text".to_string(),
            ))
        })?;
        let after_text = command.text.get(start..end).ok_or_else(|| {
            ScriptDocumentCommandError::InvalidCommand(
                "script block update would remove locked span text".to_string(),
            )
        })?;
        if before_text != after_text {
            return Err(ScriptDocumentCommandError::InvalidCommand(
                "script block update would modify locked span text".to_string(),
            ));
        }
    }

    Ok(())
}

pub(crate) fn command_document(command: &SetScriptBlockCommand) -> ScriptDocument {
    ScriptDocument {
        id: command.document_id.clone(),
        title: command.document_title.clone(),
        sort_order: command.document_sort_order,
    }
}

pub(crate) fn command_segment(command: &SetScriptBlockCommand) -> ScriptSegment {
    ScriptSegment {
        id: command.segment_id.clone(),
        document_id: command.document_id.clone(),
        source_node_id: command.source_node_id.clone(),
        start_ms: command.segment_start_ms,
        end_ms: command.segment_end_ms,
        status: command.segment_status.clone(),
        sort_order: command.segment_sort_order,
    }
}

pub(crate) fn command_block(command: &SetScriptBlockCommand) -> ScriptBlock {
    ScriptBlock {
        id: command.block_id.clone(),
        segment_id: command.segment_id.clone(),
        block_kind: command.block_kind.clone(),
        text: command.text.clone(),
        sort_order: command.sort_order,
    }
}

fn command_lock(command: &SetScriptLockCommand) -> ScriptLock {
    ScriptLock {
        id: command.lock_id.clone(),
        span_id: command.span_id.clone(),
        reason: command.reason.clone(),
    }
}

pub(crate) fn generated_span_for_block(
    block: &ScriptBlock,
    provenance: ScriptSpanProvenance,
) -> Result<ScriptSpan, ScriptDocumentCommandError> {
    let end_byte = u32::try_from(block.text.len()).map_err(|_| {
        ScriptDocumentCommandError::InvalidCommand("script block text is too large".to_string())
    })?;
    Ok(ScriptSpan {
        id: ScriptSpanId::new(format!("{}.span.main", block.id.as_str()))
            .map_err(|e| ScriptDocumentCommandError::InvalidCommand(e.to_string()))?,
        block_id: block.id.clone(),
        start_byte: 0,
        end_byte,
        provenance,
    })
}

pub(crate) fn find_block_text(
    projection: &ScriptDocumentProjection,
    block_id: &eidetic_core::contracts::ScriptBlockId,
) -> Option<FieldValue> {
    projection
        .segments
        .iter()
        .flat_map(|segment| segment.blocks.iter())
        .find(|block| block.block.id == *block_id)
        .map(|block| FieldValue::Text(block.block.text.clone()))
}

pub(crate) fn document_revision(
    document: &ScriptDocument,
    exists: bool,
    event_id: eidetic_core::contracts::ChangeEventId,
) -> ObjectRevision {
    let operation = if exists {
        RevisionOperation::Update
    } else {
        RevisionOperation::Create
    };
    ObjectRevision::new(
        ObjectKind::ScriptDocument,
        document.id.as_str(),
        event_id,
        operation,
    )
    .with_field(FieldDelta::new(
        "title",
        None,
        Some(FieldValue::Text(document.title.clone())),
    ))
    .with_field(FieldDelta::new(
        "sort_order",
        None,
        Some(FieldValue::Integer(i64::from(document.sort_order))),
    ))
}

pub(crate) fn segment_revision(
    segment: &ScriptSegment,
    before: Option<&ScriptDocumentProjection>,
    event_id: eidetic_core::contracts::ChangeEventId,
) -> ObjectRevision {
    let exists = before
        .iter()
        .flat_map(|projection| projection.segments.iter())
        .any(|projection| projection.segment.id == segment.id);
    let operation = if exists {
        RevisionOperation::Update
    } else {
        RevisionOperation::Create
    };
    ObjectRevision::new(
        ObjectKind::ScriptSegment,
        segment.id.as_str(),
        event_id,
        operation,
    )
    .with_field(FieldDelta::new(
        "document_id",
        None,
        Some(FieldValue::ObjectRef {
            kind: ObjectKind::ScriptDocument,
            id: segment.document_id.as_str().to_string(),
        }),
    ))
    .with_field(FieldDelta::new(
        "source_node_id",
        None,
        segment
            .source_node_id
            .as_ref()
            .map(|id| FieldValue::ObjectRef {
                kind: ObjectKind::TimelineNode,
                id: id.clone(),
            }),
    ))
    .with_field(FieldDelta::new(
        "start_ms",
        None,
        Some(FieldValue::Integer(
            i64::try_from(segment.start_ms).unwrap_or(i64::MAX),
        )),
    ))
    .with_field(FieldDelta::new(
        "end_ms",
        None,
        Some(FieldValue::Integer(
            i64::try_from(segment.end_ms).unwrap_or(i64::MAX),
        )),
    ))
    .with_field(FieldDelta::new(
        "status",
        None,
        Some(FieldValue::Text(
            segment_status_label(&segment.status).to_string(),
        )),
    ))
}

pub(crate) fn block_revision(
    block: &ScriptBlock,
    old_text: Option<FieldValue>,
    event_id: eidetic_core::contracts::ChangeEventId,
) -> ObjectRevision {
    let operation = if old_text.is_some() {
        RevisionOperation::Update
    } else {
        RevisionOperation::Create
    };
    ObjectRevision::new(
        ObjectKind::ScriptBlock,
        block.id.as_str(),
        event_id,
        operation,
    )
    .with_field(FieldDelta::new(
        "segment_id",
        None,
        Some(FieldValue::ObjectRef {
            kind: ObjectKind::ScriptSegment,
            id: block.segment_id.as_str().to_string(),
        }),
    ))
    .with_field(FieldDelta::new(
        "text",
        old_text,
        Some(FieldValue::Text(block.text.clone())),
    ))
    .with_field(FieldDelta::new(
        "block_kind",
        None,
        Some(FieldValue::Text(
            crate::script_store_codec::encode_block_kind(&block.block_kind).into(),
        )),
    ))
}

pub(crate) fn span_revision(
    span: &ScriptSpan,
    event_id: eidetic_core::contracts::ChangeEventId,
) -> ObjectRevision {
    ObjectRevision::new(
        ObjectKind::ScriptSpan,
        span.id.as_str(),
        event_id,
        RevisionOperation::Update,
    )
    .with_field(FieldDelta::new(
        "block_id",
        None,
        Some(FieldValue::ObjectRef {
            kind: ObjectKind::ScriptBlock,
            id: span.block_id.as_str().to_string(),
        }),
    ))
    .with_field(FieldDelta::new(
        "end_byte",
        None,
        Some(FieldValue::Integer(i64::from(span.end_byte))),
    ))
}

fn lock_revision(
    lock: &ScriptLock,
    exists: bool,
    event_id: eidetic_core::contracts::ChangeEventId,
) -> ObjectRevision {
    let operation = if exists {
        RevisionOperation::Update
    } else {
        RevisionOperation::Create
    };
    ObjectRevision::new(
        ObjectKind::ScriptLock,
        lock.id.as_str(),
        event_id,
        operation,
    )
    .with_field(FieldDelta::new(
        "span_id",
        None,
        Some(FieldValue::ObjectRef {
            kind: ObjectKind::ScriptSpan,
            id: lock.span_id.as_str().to_string(),
        }),
    ))
    .with_field(FieldDelta::new(
        "reason",
        None,
        Some(FieldValue::Text(lock.reason.clone())),
    ))
}

fn segment_status_label(value: &ScriptSegmentStatus) -> &'static str {
    match value {
        ScriptSegmentStatus::Current => "current",
        ScriptSegmentStatus::Stale => "stale",
        ScriptSegmentStatus::Regenerating => "regenerating",
    }
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum ScriptDocumentCommandError {
    #[error("invalid command: {0}")]
    InvalidCommand(String),
    #[error(transparent)]
    Store(#[from] HistoryStoreError),
}

#[cfg(test)]
#[path = "script_document_command_tests.rs"]
mod tests;
