//! Saves from the page editor. Each save replaces one scene's screenplay in one
//! transaction, or divides one scene in two. A draft based on anything but the
//! current saved scene is refused and nothing is written.
use eidetic_core::Project;
use eidetic_core::contracts::{
    ChangeEvent, ChangeEventId, ChangeEventKind, CommandEnvelope, FieldDelta, FieldValue,
    ObjectKind, ObjectRevision, ProjectionEnvelope, ReviseSceneCommand, RevisionOperation,
    SceneBlockDraft, SceneBlockRef, ScriptBlockId, ScriptBlockProjection, ScriptDocument,
    ScriptDocumentId, ScriptDocumentProjection, ScriptSegment, ScriptSegmentId,
    ScriptSegmentStatus, StartSceneCommand,
};
use eidetic_core::timeline::node::{NodeId, StoryLevel};
use eidetic_core::timeline::{Timeline, timing::TimeRange};
use rusqlite::{Connection, Transaction};

use crate::history_store::{self, HistoryStoreError, RecordChangeOutcome};
use crate::script_document_command::{self, ScriptDocumentCommandError};
use crate::script_scene_plan::{self, PlannedBlock, ScenePlan};
use crate::{
    script_segment_replace, script_store, script_store_codec, timeline_command_guard,
    timeline_node_store, timeline_relationship_store, timeline_script_placement,
};

const REVISE_TYPE: &str = "script.revise_scene";
const START_TYPE: &str = "script.start_scene";
const MAIN_DOCUMENT: &str = "script.document.main";

type Applied = (
    RecordChangeOutcome,
    ProjectionEnvelope<ScriptDocumentProjection>,
);

pub(crate) fn apply_revise_scene(
    conn: &mut Connection,
    command: &CommandEnvelope<ReviseSceneCommand>,
    created_at_ms: u64,
) -> Result<Applied, ScriptDocumentCommandError> {
    script_store::create_schema(conn)?;
    let request = &command.payload;
    // An exact replay stays valid after later edits.
    if let Some(outcome) = history_store::check_recorded_command(conn, command, REVISE_TYPE)? {
        return Ok((outcome, projection(conn, &request.document_id)?));
    }
    let read = |conn: &Connection| {
        SceneWrite::read(
            conn,
            &request.document_id,
            request.source_node_id,
            &request.expected_blocks,
            &request.blocks,
            None,
            command.id.0,
        )
    };
    let write = read(conn)?;
    let event = ChangeEvent::new(command.id, ChangeEventKind::UserEdit, "write screenplay")
        .with_created_at_ms(created_at_ms);
    let revisions = write.revisions(event.id);
    let outcome =
        history_store::record_change_with(conn, command, REVISE_TYPE, &event, &revisions, |tx| {
            // The history insert owns the writer lock. Read everything again, so
            // a change made in between is refused instead of overwritten.
            require_same(&read(tx).map_err(store_error)?, &write)?;
            write.apply(tx, event.id)
        })?;
    Ok((outcome, projection(conn, &request.document_id)?))
}

pub(crate) fn apply_start_scene(
    conn: &mut Connection,
    project: &Project,
    command: &CommandEnvelope<StartSceneCommand>,
    created_at_ms: u64,
) -> Result<Applied, ScriptDocumentCommandError> {
    script_store::create_schema(conn)?;
    let request = &command.payload;
    if let Some(outcome) = history_store::check_recorded_command(conn, command, START_TYPE)? {
        return Ok((outcome, projection(conn, &request.document_id)?));
    }
    if request.new_blocks.is_empty() {
        return Err(invalid("a new scene needs a scene heading"));
    }
    let next = divide_clip(&project.timeline, request)?;
    let new_range = clip(&next, request.new_node_id)?.time_range;
    let read = |conn: &Connection| {
        SceneWrite::read(
            conn,
            &request.document_id,
            request.source_node_id,
            &request.expected_blocks,
            &request.blocks,
            Some((request.new_node_id, new_range, &request.new_blocks)),
            command.id.0,
        )
    };
    let write = read(conn)?;
    let event = ChangeEvent::new(command.id, ChangeEventKind::UserEdit, "start a scene")
        .with_created_at_ms(created_at_ms);
    let mut revisions = timeline_revisions(&project.timeline, &next, request, event.id)?;
    revisions.extend(write.revisions(event.id));
    let kept_range = clip(&next, request.source_node_id)?.time_range;
    let outcome =
        history_store::record_change_with(conn, command, START_TYPE, &event, &revisions, |tx| {
            timeline_command_guard::validate_current_timeline(tx, &project.timeline)?;
            require_same(&read(tx).map_err(store_error)?, &write)?;
            timeline_node_store::upsert_nodes_in_transaction(tx, &next.nodes)?;
            timeline_node_store::replace_node_arcs_in_transaction(tx, &next.node_arcs)?;
            timeline_relationship_store::upsert_relationships_in_transaction(
                tx,
                &next.relationships,
            )?;
            write.apply(tx, event.id)?;
            timeline_script_placement::sync_in_transaction(
                tx,
                &[(request.source_node_id, kept_range)],
                event.id,
                revisions.len(),
            )
        })?;
    Ok((outcome, projection(conn, &request.document_id)?))
}

/// Divide the clip without giving the original a new identity. Its screenplay,
/// notes and history all refer to that identity.
fn divide_clip(
    timeline: &Timeline,
    request: &StartSceneCommand,
) -> Result<Timeline, ScriptDocumentCommandError> {
    let node = clip(timeline, request.source_node_id)?;
    if node.level != StoryLevel::Scene {
        return Err(invalid("a new scene can only follow a scene clip"));
    }
    if node.locked {
        return Err(invalid("unlock this clip before dividing it"));
    }
    let mut next = timeline.clone();
    let temporary = NodeId(uuid::Uuid::new_v4());
    next.split_node(
        node.id,
        division(node.time_range, request),
        temporary,
        request.new_node_id,
    )
    .map_err(|error| invalid(&error.to_string()))?;
    for other in &mut next.nodes {
        if other.id == temporary {
            let range = other.time_range;
            *other = node.clone();
            other.time_range = range;
        } else if other.id == request.new_node_id {
            other.name = request.new_node_name.trim().to_owned();
            other.beat_type = None;
        } else if other.parent_id == Some(temporary) {
            other.parent_id = Some(node.id);
        }
    }
    for arc in &mut next.node_arcs {
        if arc.node_id == temporary {
            arc.node_id = node.id;
        }
    }
    for relationship in &mut next.relationships {
        if relationship.from_node == temporary {
            relationship.from_node = node.id;
        }
        if relationship.to_node == temporary {
            relationship.to_node = node.id;
        }
        // The core split sends incoming links to the later half. The original
        // scene is still here, so links stay with it.
        if relationship.to_node == request.new_node_id {
            relationship.to_node = node.id;
        }
    }
    if clip(&next, request.new_node_id)?.name.is_empty() {
        return Err(invalid("a new scene needs a scene heading"));
    }
    Ok(next)
}

/// Share the clip's time by the amount of screenplay on each side. Neither
/// scene gets less than a tenth, so both stay easy to select on the timeline.
fn division(range: TimeRange, request: &StartSceneCommand) -> u64 {
    let lines = |blocks: &[SceneBlockDraft]| {
        blocks
            .iter()
            .map(|block| 1 + block.text.chars().count() as u64 / 60)
            .sum::<u64>()
    };
    let (kept, moved) = (lines(&request.blocks), lines(&request.new_blocks));
    let duration = range.end_ms - range.start_ms;
    let share = duration.saturating_mul(kept) / (kept + moved).max(1);
    range.start_ms + share.clamp(duration / 10, duration - duration / 10)
}

fn clip(
    timeline: &Timeline,
    id: NodeId,
) -> Result<&eidetic_core::timeline::node::StoryNode, ScriptDocumentCommandError> {
    timeline
        .node(id)
        .map_err(|_| invalid("this scene is no longer on the timeline"))
}

fn timeline_revisions(
    before: &Timeline,
    after: &Timeline,
    request: &StartSceneCommand,
    event_id: ChangeEventId,
) -> Result<Vec<ObjectRevision>, ScriptDocumentCommandError> {
    let revision = |id: NodeId, operation| {
        ObjectRevision::new(
            ObjectKind::TimelineNode,
            id.0.to_string(),
            event_id,
            operation,
        )
    };
    let time = |value: u64| Some(FieldValue::Integer(value as i64));
    let old = clip(before, request.source_node_id)?;
    let kept = clip(after, request.source_node_id)?;
    let new = clip(after, request.new_node_id)?;
    let mut revisions =
        vec![
            revision(kept.id, RevisionOperation::Update).with_field(FieldDelta::new(
                "end_ms",
                time(old.time_range.end_ms),
                time(kept.time_range.end_ms),
            )),
        ];
    let mut created = revision(new.id, RevisionOperation::Create);
    for (key, value) in [
        ("name", Some(FieldValue::Text(new.name.clone()))),
        (
            "parent_id",
            new.parent_id.map(|id| FieldValue::Text(id.0.to_string())),
        ),
        (
            "level",
            Some(FieldValue::Text(
                crate::timeline_command_history_codec::encode_story_level(new.level),
            )),
        ),
        ("start_ms", time(new.time_range.start_ms)),
        ("end_ms", time(new.time_range.end_ms)),
        ("sort_order", time(u64::from(new.sort_order))),
    ] {
        created = created.with_field(FieldDelta::new(key, None, value));
    }
    let arcs = after.arcs_for_node(new.id);
    if !arcs.is_empty() {
        let arcs = crate::timeline_command_history_codec::encode_arc_ids(&arcs)
            .map_err(|error| invalid(&error.to_string()))?;
        created = created.with_field(FieldDelta::new(
            "arc_ids",
            None,
            Some(FieldValue::Text(arcs)),
        ));
    }
    revisions.push(created);
    for child in after.children_of(new.id) {
        revisions.push(
            revision(child.id, RevisionOperation::Update).with_field(FieldDelta::new(
                "parent_id",
                Some(FieldValue::Text(old.id.0.to_string())),
                Some(FieldValue::Text(new.id.0.to_string())),
            )),
        );
    }
    Ok(revisions)
}

#[derive(Debug, PartialEq, Eq)]
struct SceneWrite {
    document: ScriptDocument,
    create_document: bool,
    segments: Vec<SegmentWrite>,
    plan: ScenePlan,
}

#[derive(Debug, PartialEq, Eq)]
struct SegmentWrite {
    segment: ScriptSegment,
    create: bool,
}

impl SceneWrite {
    fn read(
        conn: &Connection,
        document_id: &ScriptDocumentId,
        node_id: NodeId,
        expected: &[SceneBlockRef],
        blocks: &[SceneBlockDraft],
        new_scene: Option<(NodeId, TimeRange, &Vec<SceneBlockDraft>)>,
        write_id: uuid::Uuid,
    ) -> Result<Self, ScriptDocumentCommandError> {
        if document_id.as_str() != MAIN_DOCUMENT {
            return Err(invalid("writing requires the main screenplay document"));
        }
        let node = timeline_node_store::load_node_ancestor_stack(conn, node_id)?
            .into_iter()
            .find(|node| node.id == node_id)
            .ok_or_else(|| invalid("this scene is no longer on the timeline"))?;
        let saved = script_store::load_document_projection(conn, document_id)?;
        let create_document = saved.is_none();
        let (document, saved_segments) = match saved {
            Some(saved) => (saved.document, saved.segments),
            None => (
                ScriptDocument {
                    id: document_id.clone(),
                    title: conn
                        .query_row("SELECT name FROM project WHERE id = 1", [], |row| {
                            row.get(0)
                        })
                        .map_err(HistoryStoreError::from)?,
                    sort_order: 0,
                },
                Vec::new(),
            ),
        };
        let source = segment(document_id, node_id, node.time_range)?;
        let existing = saved_segments
            .into_iter()
            .find(|saved| saved.segment.id == source.id);
        let before: Vec<ScriptBlockProjection> = existing
            .as_ref()
            .map(|saved| saved.blocks.clone())
            .unwrap_or_default();
        let mut segments = vec![SegmentWrite {
            create: existing.is_none(),
            segment: existing.map_or(source, |saved| saved.segment),
        }];
        let mut targets = vec![blocks];
        if let Some((node_id, range, blocks)) = new_scene {
            segments.push(SegmentWrite {
                create: true,
                segment: segment(document_id, node_id, range)?,
            });
            targets.push(blocks);
        }
        let targets: Vec<_> = segments
            .iter()
            .map(|write| &write.segment.id)
            .zip(targets)
            .collect();
        let plan = script_scene_plan::plan(&before, expected, &targets, write_id)
            .map_err(|message| invalid(&message))?;
        Ok(Self {
            document,
            create_document,
            segments,
            plan,
        })
    }

    fn revisions(&self, event_id: ChangeEventId) -> Vec<ObjectRevision> {
        let mut revisions = Vec::new();
        if self.create_document {
            revisions.push(script_document_command::document_revision(
                &self.document,
                false,
                event_id,
            ));
        }
        for (index, (write, blocks)) in self.segments.iter().zip(&self.plan.scenes).enumerate() {
            revisions.push(self.segment_revision(index, write, blocks, event_id));
            for planned in blocks.iter().filter(|planned| planned.rewritten) {
                revisions.push(script_document_command::block_revision(
                    &planned.block,
                    planned
                        .before
                        .as_ref()
                        .map(|before| FieldValue::Text(before.block.text.clone())),
                    event_id,
                ));
                revisions.extend(span_revisions(planned, event_id));
            }
        }
        for removed in &self.plan.removed {
            revisions.push(
                ObjectRevision::new(
                    ObjectKind::ScriptBlock,
                    removed.block.id.as_str(),
                    event_id,
                    RevisionOperation::Delete,
                )
                .with_field(FieldDelta::new(
                    "text",
                    Some(FieldValue::Text(removed.block.text.clone())),
                    None,
                )),
            );
            revisions.extend(
                removed
                    .spans
                    .iter()
                    .map(|span| deleted_span(span, event_id)),
            );
        }
        revisions
    }

    /// Work that used this scene depends on its set of blocks and their order,
    /// so both are recorded on the segment.
    fn segment_revision(
        &self,
        index: usize,
        write: &SegmentWrite,
        blocks: &[PlannedBlock],
        event_id: ChangeEventId,
    ) -> ObjectRevision {
        let mut revision = if write.create {
            script_document_command::segment_revision(&write.segment, None, event_id)
        } else {
            ObjectRevision::new(
                ObjectKind::ScriptSegment,
                write.segment.id.as_str(),
                event_id,
                RevisionOperation::Update,
            )
        };
        let reference = |id: &ScriptBlockId| {
            Some(FieldValue::ObjectRef {
                kind: ObjectKind::ScriptBlock,
                id: id.as_str().into(),
            })
        };
        for planned in blocks.iter().filter(|planned| planned.before.is_none()) {
            let id = &planned.block.id;
            revision = revision.with_field(FieldDelta::new(
                format!("block.{}", id.as_str()),
                None,
                reference(id),
            ));
        }
        if index == 0 {
            for removed in &self.plan.removed {
                let id = &removed.block.id;
                revision = revision.with_field(FieldDelta::new(
                    format!("block.{}", id.as_str()),
                    reference(id),
                    None,
                ));
            }
        }
        let order = blocks
            .iter()
            .map(|planned| planned.block.id.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        revision.with_field(FieldDelta::new(
            "block_order",
            None,
            Some(FieldValue::Text(order)),
        ))
    }

    fn apply(
        &self,
        tx: &Transaction<'_>,
        event_id: ChangeEventId,
    ) -> Result<(), HistoryStoreError> {
        if self.create_document {
            script_store::upsert_document_in_transaction(tx, &self.document, event_id)?;
        }
        for (write, blocks) in self.segments.iter().zip(&self.plan.scenes) {
            let segment_id = &write.segment.id;
            if write.create {
                script_store::upsert_segment_in_transaction(tx, &write.segment, event_id)?;
            } else {
                tx.execute(
                    "UPDATE script_segments SET updated_event_id = ?1 WHERE id = ?2",
                    rusqlite::params![event_id.0.to_string(), segment_id.as_str()],
                )?;
            }
            for planned in blocks {
                if !planned.rewritten {
                    // Position belongs to the scene. Moving a block does not
                    // change its text, so its write identity stays the same.
                    tx.execute(
                        "UPDATE script_blocks SET sort_order = ?1 WHERE id = ?2",
                        rusqlite::params![planned.block.sort_order, planned.block.id.as_str()],
                    )?;
                    continue;
                }
                script_store::upsert_block_in_transaction(tx, &planned.block, event_id)?;
                for span in &planned.spans {
                    script_store::upsert_span_in_transaction(tx, span, event_id)?;
                }
                let kept: Vec<_> = planned.spans.iter().map(|span| span.id.clone()).collect();
                script_segment_replace::delete_omitted_block_spans_in_transaction(
                    tx,
                    &planned.block.id,
                    &kept,
                    event_id,
                )?;
            }
            let kept: Vec<_> = blocks
                .iter()
                .map(|planned| planned.block.id.clone())
                .collect();
            script_segment_replace::delete_omitted_segment_blocks_in_transaction(
                tx, segment_id, &kept, event_id,
            )?;
        }
        Ok(())
    }
}

fn segment(
    document_id: &ScriptDocumentId,
    node_id: NodeId,
    range: TimeRange,
) -> Result<ScriptSegment, ScriptDocumentCommandError> {
    Ok(ScriptSegment {
        id: ScriptSegmentId::new(format!("script.segment.{}", node_id.0))
            .map_err(|error| invalid(&error.to_string()))?,
        document_id: document_id.clone(),
        source_node_id: Some(node_id.0.to_string()),
        start_ms: range.start_ms,
        end_ms: range.end_ms,
        status: ScriptSegmentStatus::Current,
        sort_order: 0,
    })
}

fn span_revisions(planned: &PlannedBlock, event_id: ChangeEventId) -> Vec<ObjectRevision> {
    let before = planned
        .before
        .as_ref()
        .map_or(&[][..], |before| before.spans.as_slice());
    let written = planned.spans.iter().map(|span| {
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
        revision
    });
    let removed = before
        .iter()
        .filter(|old| !planned.spans.iter().any(|span| span.id == old.id))
        .map(|span| deleted_span(span, event_id));
    written.chain(removed).collect()
}

fn deleted_span(
    span: &eidetic_core::contracts::ScriptSpan,
    event_id: ChangeEventId,
) -> ObjectRevision {
    ObjectRevision::new(
        ObjectKind::ScriptSpan,
        span.id.as_str(),
        event_id,
        RevisionOperation::Delete,
    )
}

fn require_same(current: &SceneWrite, planned: &SceneWrite) -> Result<(), HistoryStoreError> {
    if current == planned {
        Ok(())
    } else {
        Err(HistoryStoreError::InvalidValue(
            "this scene changed while it was being saved; compare it before saving".into(),
        ))
    }
}

fn projection(
    conn: &Connection,
    document_id: &ScriptDocumentId,
) -> Result<ProjectionEnvelope<ScriptDocumentProjection>, ScriptDocumentCommandError> {
    script_store::load_document_projection_envelope(conn, document_id)?
        .ok_or_else(|| invalid("screenplay document is unavailable"))
}

fn store_error(error: ScriptDocumentCommandError) -> HistoryStoreError {
    HistoryStoreError::InvalidValue(error.to_string())
}

fn invalid(message: &str) -> ScriptDocumentCommandError {
    ScriptDocumentCommandError::InvalidCommand(message.into())
}

#[cfg(test)]
#[path = "script_scene_revise_tests.rs"]
mod tests;
