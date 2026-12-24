use super::*;
use crate::{script_document_command, timeline_command_history};
use eidetic_core::Project;
use eidetic_core::timeline::node::NodeId;

pub(crate) fn fixture() -> (
    Connection,
    Project,
    CommandEnvelope<GenerateScriptBlockCommand>,
) {
    let (conn, project, blocks) = crate::script_context_scope::tests::fixture();
    let node_id = crate::script_context_scope::tests::node(&blocks[1]);
    let node = project.timeline.node(node_id).unwrap();
    let mut block = blocks[1].clone();
    block.segment_id = ScriptSegmentId::new(format!("script.segment.{}", node_id.0)).unwrap();
    block.block_id = ScriptBlockId::new(format!("script.block.{}.generated", node_id.0)).unwrap();
    block.span_provenance = ScriptSpanProvenance::AiGenerated;
    block.text = "Synthetic new canonical scene.\n\n".into();
    let command = CommandEnvelope::new(GenerateScriptBlockCommand {
        story: None,
        gap_texts: None,
        arc_description_applicability: None,
        timeline_title_inputs: None,
        ancestor_notes_inputs: None,
        arc_inputs: None,
        block,
        script_inputs: None,
        bible_node_name_inputs: None,
        bible_relationship_inputs: None,
        bible_inputs: None,
        bible_context_scope: None,
        script_context_scope: None,
        target_binding: Some(capture(&conn, node).unwrap()),
    });
    (conn, project, command)
}

fn snapshot(conn: &Connection) -> (String, Vec<i64>) {
    let doc = script_store::load_document_projection(
        conn,
        &ScriptDocumentId::new("script.document.main").unwrap(),
    )
    .unwrap();
    let counts = [
        "commands",
        "change_events",
        "object_revisions",
        "semantic_dependencies",
    ]
    .map(|table| {
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .unwrap()
    });
    (serde_json::to_string(&doc).unwrap(), counts.into())
}

fn apply(conn: &mut Connection, command: &CommandEnvelope<GenerateScriptBlockCommand>) {
    script_document_command::apply_generated_script_block(conn, command, 100).unwrap();
}

fn refuse(conn: &mut Connection, command: &CommandEnvelope<GenerateScriptBlockCommand>) {
    let before = snapshot(conn);
    assert!(script_document_command::apply_generated_script_block(conn, command, 100).is_err());
    assert_eq!(
        snapshot(conn),
        before,
        "refusal cannot write screenplay or history"
    );
}

#[test]
fn manual_timeline_notes_edit_marks_its_saved_generated_screenplay_for_review() {
    let (mut conn, mut project, mut command) = fixture();
    let node_id = command.payload.target_binding.as_ref().unwrap().node_id;
    for (index, notes) in [
        "Mara conceals the witness.",
        "  Mara reveals the witness — 雨.\n\n  ",
    ]
    .into_iter()
    .enumerate()
    {
        project.timeline.nodes = timeline_node_store::load_nodes(&conn).unwrap();
        timeline_command_history::record_set_timeline_node_notes_history(
            &mut conn,
            &project,
            &CommandEnvelope::new(SetTimelineNodeNotesCommand {
                expected: None,
                node_id,
                notes: notes.into(),
            }),
            110 + index as u64,
        )
        .unwrap();
        if index == 0 {
            project.timeline.nodes = timeline_node_store::load_nodes(&conn).unwrap();
            command.payload.target_binding =
                Some(capture(&conn, project.timeline.node(node_id).unwrap()).unwrap());
            apply(&mut conn, &command);
        }
    }
    let review =
        crate::script_impact_projection::load_impact(&conn, &command.payload.block.segment_id)
            .unwrap()
            .unwrap();
    assert!(
        review.needs_review,
        "authored timeline Notes changed after generation, but saved screenplay has no review cause"
    );
}

#[test]
fn canonical_generation_commits_status_and_preserves_every_prior_authored_block() {
    let (mut conn, project, command) = fixture();
    let before = script_store::load_document_projection(&conn, &command.payload.block.document_id)
        .unwrap()
        .unwrap();
    apply(&mut conn, &command);
    let after = script_store::load_document_projection(&conn, &command.payload.block.document_id)
        .unwrap()
        .unwrap();
    for segment in &before.segments {
        let retained = after
            .segments
            .iter()
            .find(|s| s.segment.id == segment.segment.id)
            .unwrap();
        assert_eq!(retained.segment, segment.segment);
        assert_eq!(retained.blocks, segment.blocks);
    }
    let node_id = command.payload.target_binding.as_ref().unwrap().node_id;
    let node = timeline_node_store::load_node_ancestor_stack(&conn, node_id)
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(
        node.content.notes,
        project.timeline.node(node_id).unwrap().content.notes
    );
    assert_eq!(
        node.content.status,
        eidetic_core::timeline::node::ContentStatus::HasContent
    );
    assert_eq!(
        snapshot(&conn),
        {
            let before = snapshot(&conn);
            apply(&mut conn, &command);
            before
        },
        "replay ignores now changed revisions without another write"
    );
}

#[test]
fn delayed_generation_refuses_intervening_human_output_even_after_text_aba() {
    let (mut conn, project, first) = fixture();
    apply(&mut conn, &first);
    let mut delayed = first.clone();
    delayed.id = CommandId(uuid::Uuid::new_v4());
    let node_id = first.payload.target_binding.as_ref().unwrap().node_id;
    delayed.payload.target_binding =
        Some(capture(&conn, project.timeline.node(node_id).unwrap()).unwrap());
    delayed.payload.block.text = "Delayed synthetic output".into();
    for text in [
        "Exact newer human output\n\n",
        first.payload.block.text.as_str(),
    ] {
        let document =
            script_store::load_document_projection(&conn, &first.payload.block.document_id)
                .unwrap()
                .unwrap();
        let block = document
            .segments
            .iter()
            .flat_map(|s| &s.blocks)
            .find(|b| b.block.id == first.payload.block.block_id)
            .unwrap();
        crate::script_block_edit::apply_edit_script_block(
            &mut conn,
            &CommandEnvelope::new(EditScriptBlockCommand {
                block_kind: None,
                document_id: first.payload.block.document_id.clone(),
                block_id: block.block.id.clone(),
                expected_revision_event_id: block.revision_event_id.unwrap(),
                text: text.into(),
            }),
            110,
        )
        .unwrap();
        refuse(&mut conn, &delayed);
    }
    // Current custody admits a new generation, but never one that would
    // overwrite the writer's text.
    let current = capture(&conn, project.timeline.node(node_id).unwrap()).unwrap();
    validate_admission(&conn, &current).unwrap();
    assert_eq!(current.scene.as_ref().unwrap().anchors.len(), 1);
    delayed.payload.target_binding = Some(current);
    refuse(&mut conn, &delayed);
}

#[test]
fn notes_edit_and_restore_advances_target_revision_and_refuses_delayed_output() {
    let (mut conn, mut project, command) = fixture();
    let node_id = command.payload.target_binding.as_ref().unwrap().node_id;
    let old = project
        .timeline
        .node(node_id)
        .unwrap()
        .content
        .notes
        .clone();
    for notes in ["Exact later notes — 雨".to_string(), old] {
        timeline_command_history::record_set_timeline_node_notes_history(
            &mut conn,
            &project,
            &CommandEnvelope::new(SetTimelineNodeNotesCommand {
                expected: None,
                node_id,
                notes: notes.clone(),
            }),
            110,
        )
        .unwrap();
        project.timeline.nodes = timeline_node_store::load_nodes(&conn).unwrap();
        refuse(&mut conn, &command);
    }
}

#[test]
fn retime_restore_lock_restore_and_delete_all_refuse_delayed_generation() {
    for operation in ["retime", "lock", "delete"] {
        let (mut conn, mut project, command) = fixture();
        let node_id = command.payload.target_binding.as_ref().unwrap().node_id;
        match operation {
            "retime" => {
                for start in [4500, 4000] {
                    timeline_command_history::record_set_timeline_node_range_history(
                        &mut conn,
                        &project,
                        &CommandEnvelope::new(SetTimelineNodeRangeCommand {
                            node_id,
                            start_ms: start,
                            end_ms: start + 500,
                            expected: None,
                        }),
                        110,
                    )
                    .unwrap();
                    project.timeline.node_mut(node_id).unwrap().time_range =
                        eidetic_core::timeline::timing::TimeRange::new(start, start + 500).unwrap();
                    refuse(&mut conn, &command);
                }
            }
            "lock" => {
                for locked in [true, false] {
                    timeline_command_history::record_set_timeline_node_lock_history(
                        &mut conn,
                        &project,
                        &CommandEnvelope::new(SetTimelineNodeLockCommand { node_id, locked }),
                        110,
                    )
                    .unwrap();
                    project.timeline.node_mut(node_id).unwrap().locked = locked;
                    refuse(&mut conn, &command);
                }
            }
            _ => {
                crate::timeline_node_delete_history::record_delete_timeline_node_history(
                    &mut conn,
                    &project,
                    &CommandEnvelope::new(DeleteTimelineNodeCommand { node_id }),
                    110,
                )
                .unwrap();
                refuse(&mut conn, &command);
            }
        }
    }
}

#[test]
fn manual_append_after_admission_refuses_output_without_touching_new_authored_text() {
    let (mut conn, project, first) = fixture();
    apply(&mut conn, &first);
    let node_id = first.payload.target_binding.as_ref().unwrap().node_id;
    let mut delayed = first.clone();
    delayed.id = CommandId(uuid::Uuid::new_v4());
    delayed.payload.target_binding =
        Some(capture(&conn, project.timeline.node(node_id).unwrap()).unwrap());
    crate::script_block_create::apply_create_script_block(
        &mut conn,
        &CommandEnvelope::new(CreateScriptBlockCommand {
            document_id: first.payload.block.document_id.clone(),
            source_node_id: node_id,
            expected_start_ms: first.payload.block.segment_start_ms,
            expected_end_ms: first.payload.block.segment_end_ms,
            block_kind: ScriptBlockKind::Action,
            text: "Exact authored append survives.\n\n".into(),
        }),
        110,
    )
    .unwrap();
    refuse(&mut conn, &delayed);
}

#[test]
fn forged_target_or_completion_placement_is_refused_transactionally() {
    for field in ["node", "placement", "block"] {
        let (mut conn, _, mut command) = fixture();
        match field {
            "node" => {
                command.payload.target_binding.as_mut().unwrap().node_id =
                    NodeId(uuid::Uuid::new_v4())
            }
            "placement" => command.payload.block.segment_start_ms += 1,
            _ => {
                command.payload.block.block_id = ScriptBlockId::new("another.human.block").unwrap()
            }
        }
        refuse(&mut conn, &command);
    }
}

/// A generation of the fixture scene written as gap texts, against the scene as
/// it is saved now.
fn gap_generation(
    conn: &Connection,
    template: &CommandEnvelope<GenerateScriptBlockCommand>,
    gaps: &[&str],
) -> CommandEnvelope<GenerateScriptBlockCommand> {
    let node_id = template.payload.target_binding.as_ref().unwrap().node_id;
    let node = timeline_node_store::load_node_ancestor_stack(conn, node_id)
        .unwrap()
        .into_iter()
        .find(|node| node.id == node_id)
        .unwrap();
    let gaps: Vec<String> = gaps.iter().map(|gap| gap.to_string()).collect();
    let blocks = target_blocks(conn, template);
    let mut command = template.clone();
    command.id = CommandId(uuid::Uuid::new_v4());
    let layout = SceneLayout::read(&blocks).unwrap();
    let scene = layout.assemble(node_id, &gaps, command.id.0).unwrap();
    let primary = scene.primary();
    command.payload.block.block_id = primary.id.clone();
    command.payload.block.block_kind = primary.block_kind.clone();
    command.payload.block.text = primary.text.clone();
    command.payload.block.sort_order = primary.sort_order;
    command.payload.target_binding = Some(capture(conn, &node).unwrap());
    command.payload.gap_texts = Some(gaps);
    command
}

fn target_blocks(
    conn: &Connection,
    command: &CommandEnvelope<GenerateScriptBlockCommand>,
) -> Vec<ScriptBlockProjection> {
    script_store::load_blocks(conn, &command.payload.block.segment_id).unwrap()
}

fn texts(blocks: &[ScriptBlockProjection]) -> Vec<&str> {
    blocks.iter().map(|b| b.block.text.as_str()).collect()
}

fn write_line(
    conn: &mut Connection,
    command: &CommandEnvelope<GenerateScriptBlockCommand>,
    text: &str,
) {
    let block = &command.payload.block;
    crate::script_block_create::apply_create_script_block(
        conn,
        &CommandEnvelope::new(CreateScriptBlockCommand {
            document_id: block.document_id.clone(),
            source_node_id: command.payload.target_binding.as_ref().unwrap().node_id,
            expected_start_ms: block.segment_start_ms,
            expected_end_ms: block.segment_end_ms,
            block_kind: ScriptBlockKind::Dialogue,
            text: text.into(),
        }),
        110,
    )
    .unwrap();
}

fn lock(conn: &mut Connection, span: &ScriptSpanId) {
    script_document_command::apply_set_script_lock(
        conn,
        &CommandEnvelope::new(SetScriptLockCommand {
            lock_id: ScriptLockId::new("lock.keep").unwrap(),
            span_id: span.clone(),
            reason: "keep".into(),
        }),
        110,
    )
    .unwrap();
}

#[test]
fn repeated_gap_generation_keeps_the_writers_blocks_and_replays_exactly() {
    let (mut conn, _, template) = fixture();
    write_line(&mut conn, &template, "First — 雨.\n\n");
    write_line(&mut conn, &template, "Second.");
    let written = target_blocks(&conn, &template);

    let first = gap_generation(&conn, &template, &["Opening.", "Middle.", "Ending."]);
    apply(&mut conn, &first);
    let second = gap_generation(&conn, &template, &["", "New middle.", "New ending."]);
    apply(&mut conn, &second);

    let saved = target_blocks(&conn, &template);
    assert_eq!(
        texts(&saved),
        ["First — 雨.\n\n", "New middle.", "Second.", "New ending."]
    );
    for (now, before) in [(&saved[0], &written[0]), (&saved[2], &written[1])] {
        assert_eq!(now.block.id, before.block.id);
        assert_eq!(now.block.block_kind, ScriptBlockKind::Dialogue);
        assert_eq!(now.revision_event_id, before.revision_event_id);
        assert_eq!(now.spans, before.spans);
    }
    let settled = snapshot(&conn);
    apply(&mut conn, &second);
    apply(&mut conn, &first);
    assert_eq!(snapshot(&conn), settled, "replay writes nothing");
}

#[test]
fn a_line_edited_or_locked_during_generation_refuses_the_late_answer() {
    for change in ["edit", "lock"] {
        let (mut conn, _, template) = fixture();
        write_line(&mut conn, &template, "Mine.");
        let first = gap_generation(&conn, &template, &["Opening.", ""]);
        apply(&mut conn, &first);
        let late = gap_generation(&conn, &template, &["Late.", ""]);
        let blocks = target_blocks(&conn, &template);
        if change == "edit" {
            // Edited to other text and back: the words match, the revision does not.
            for text in ["Changed.", "Mine."] {
                let block = &target_blocks(&conn, &template)[1];
                crate::script_block_edit::apply_edit_script_block(
                    &mut conn,
                    &CommandEnvelope::new(EditScriptBlockCommand {
                        block_kind: None,
                        document_id: template.payload.block.document_id.clone(),
                        block_id: block.block.id.clone(),
                        expected_revision_event_id: block.revision_event_id.unwrap(),
                        text: text.into(),
                    }),
                    110,
                )
                .unwrap();
            }
        } else {
            lock(&mut conn, &blocks[0].spans[0].id);
        }
        refuse(&mut conn, &late);
    }
}

#[test]
fn a_locked_draft_survives_a_new_generation() {
    let (mut conn, _, template) = fixture();
    let first = gap_generation(&conn, &template, &["Keep this draft."]);
    apply(&mut conn, &first);
    let before = target_blocks(&conn, &template);
    lock(&mut conn, &before[0].spans[0].id);
    let next = gap_generation(&conn, &template, &["Before.", "After."]);
    apply(&mut conn, &next);
    let saved = target_blocks(&conn, &template);
    assert_eq!(texts(&saved), ["Before.", "Keep this draft.", "After."]);
    assert_eq!(saved[1].block.id, before[0].block.id);
    assert_eq!(saved[1].spans, before[0].spans);
    assert_eq!(saved[1].locks.len(), 1);
}

#[test]
fn a_gap_command_that_misstates_its_output_is_refused() {
    let (mut conn, _, template) = fixture();
    write_line(&mut conn, &template, "Mine.");
    let honest = gap_generation(&conn, &template, &["Opening.", "Ending."]);
    let mut forged = Vec::new();
    for case in 0..4 {
        let mut command = honest.clone();
        match case {
            0 => command.payload.block.text = "Something else.".into(),
            1 => command.payload.gap_texts = Some(vec!["Opening.".into()]),
            2 => command.payload.target_binding = None,
            _ => command.payload.target_binding.as_mut().unwrap().scene = None,
        }
        forged.push(command);
    }
    for command in &forged {
        refuse(&mut conn, command);
    }
}

#[test]
fn receipts_saved_before_passages_were_captured_still_load() {
    let (_, _, command) = fixture();
    let mut json = serde_json::to_value(&command.payload).unwrap();
    assert!(json.get("gap_texts").is_none());
    json["target_binding"]
        .as_object_mut()
        .unwrap()
        .remove("scene")
        .unwrap();
    let old: GenerateScriptBlockCommand = serde_json::from_value(json.clone()).unwrap();
    assert!(old.target_binding.as_ref().unwrap().scene.is_none());
    assert_eq!(serde_json::to_value(&old).unwrap(), json);
}

#[test]
fn a_block_write_cannot_drop_a_locked_span_or_use_an_outdated_one() {
    let (mut conn, _, template) = fixture();
    let first = gap_generation(&conn, &template, &["Keep this draft."]);
    apply(&mut conn, &first);
    let block = target_blocks(&conn, &template).remove(0);
    lock(&mut conn, &block.spans[0].id);
    let event = block.revision_event_id.unwrap();
    let mut outdated = block.spans.clone();
    outdated[0].end_byte -= 1;
    let tx = conn.transaction().unwrap();
    for (before, after) in [(&block.spans, &Vec::new()), (&outdated, &block.spans)] {
        assert!(
            crate::script_span_ownership::write_spans_in_transaction(
                &tx,
                &block.block.id,
                before,
                after,
                event,
            )
            .is_err()
        );
    }
}
