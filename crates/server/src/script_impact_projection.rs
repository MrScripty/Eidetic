use eidetic_core::contracts::{
    ChangeEventId, ScriptBlockKind, ScriptContextBlock, ScriptImpactCause, ScriptImpactProjection,
    ScriptImpactReason, ScriptSegmentId, SemanticDependencyEndpoint, StoryImpactCause,
};
use rusqlite::{Connection, OptionalExtension, params};

use crate::history_store::HistoryStoreError;
use crate::semantic_dependency_store::{
    self, DependencyDirection, DependencyEndpointFilter, SemanticDependencyFilter,
};

use crate::story_memory::impact::{KeyedCause, StoryImpacts};

/// One segment alone. A whole script reads story memory once for all of them.
#[cfg(test)]
pub(crate) fn load_impact(
    conn: &Connection,
    segment: &ScriptSegmentId,
) -> Result<Option<ScriptImpactProjection>, HistoryStoreError> {
    load_impact_with(conn, segment, StoryImpacts::load(conn)?.as_ref())
}

/// `None` for text the AI did not write. Causes the writer has already looked
/// at and kept are left out.
pub(crate) fn load_impact_with(
    conn: &Connection,
    segment: &ScriptSegmentId,
    story: Option<&StoryImpacts<'_>>,
) -> Result<Option<ScriptImpactProjection>, HistoryStoreError> {
    let generation = conn
        .query_row(
            "SELECT event_id, inputs_known, block_id FROM script_generations
        WHERE segment_id = ?1 ORDER BY rowid DESC LIMIT 1",
            [segment.as_str()],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, bool>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?;
    let Some((event, lineage_available, block)) = generation else {
        return Ok(None);
    };
    let generation_event_id = parse_event(&event)?;
    let dependencies = semantic_dependency_store::load_semantic_dependency_projection(
        conn,
        &SemanticDependencyFilter {
            endpoint: DependencyEndpointFilter {
                kind: "script_segment".into(),
                id: segment.as_str().into(),
                part_key: None,
                field_key: None,
            },
            direction: DependencyDirection::Source,
        },
    )
    .map_err(|error| HistoryStoreError::InvalidValue(error.to_string()))?
    .payload
    .dependencies;
    let fact_edit = crate::script_fact_evidence::evidence(
        conn,
        segment,
        generation_event_id,
        &block,
        &dependencies,
    )?;
    let read = ScreenplayRead::load(conn, generation_event_id)?;
    let mut causes = Vec::new();
    for dependency in dependencies {
        if dependency
            .id
            .as_str()
            .contains(".arc_description_applicability.")
        {
            continue;
        }
        let Some(ref binding) = dependency.revision_binding else {
            continue;
        };
        if binding.source_revision_event_id != generation_event_id {
            continue;
        }
        if matches!(
            dependency.target,
            SemanticDependencyEndpoint::TimelineNode { .. }
        ) {
            if let Some(cause) =
                crate::script_context_scope::cause(conn, generation_event_id, segment, &dependency)?
            {
                causes.push(cause);
            }
            continue;
        }
        let is_screenplay = matches!(
            dependency.target,
            SemanticDependencyEndpoint::ScriptBlock { .. }
                | SemanticDependencyEndpoint::ScriptSegment { .. }
        );
        let state = match &dependency.target {
            SemanticDependencyEndpoint::ScriptBlock { block_id } => conn.query_row(
                "SELECT COALESCE(b.deleted_event_id, b.updated_event_id), b.deleted_event_id IS NOT NULL OR s.deleted_event_id IS NOT NULL OR d.deleted_event_id IS NOT NULL, s.id
                 FROM script_blocks b JOIN script_segments s ON s.id = b.segment_id
                 JOIN script_documents d ON d.id = s.document_id WHERE b.id = ?1", [block_id.as_str()],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?, row.get::<_, String>(2)?))).optional()?,
            SemanticDependencyEndpoint::ScriptSegment { segment_id } => conn.query_row(
                "SELECT s.updated_event_id, s.deleted_event_id IS NOT NULL OR d.deleted_event_id IS NOT NULL, s.id
                 FROM script_segments s JOIN script_documents d ON d.id = s.document_id WHERE s.id = ?1", [segment_id.as_str()],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?, row.get::<_, String>(2)?))).optional()?,
            SemanticDependencyEndpoint::StoryArcField { .. } =>
                crate::story_arc_lineage::current_revision(conn, &dependency.target)?
                    .map(|revision| (revision.0.to_string(), false, String::new())),
            SemanticDependencyEndpoint::BibleField { field_id: Some(_), .. } =>
                crate::bible_field_lineage::current_revision(conn, &dependency.target)?
                    .map(|revision| (revision.0.to_string(), false, String::new())),
            SemanticDependencyEndpoint::BibleNode { .. } =>
                crate::bible_node_name_lineage::current_revision(conn, &dependency.target)?
                    .map(|revision| (revision.0.to_string(), false, String::new())),
            SemanticDependencyEndpoint::BibleEdge { .. } =>
                crate::bible_relationship_lineage::current_revision(conn, &dependency.target)?
                    .map(|revision| (revision.0.to_string(), false, String::new())),
            _ => continue,
        };
        // A generation can read its own previous draft. Retain that audit input
        // but do not flag its intentional replacement as an external impact.
        if state
            .as_ref()
            .is_some_and(|(_, _, input_segment)| input_segment == segment.as_str())
        {
            continue;
        }
        // An edit that was undone leaves what this scene was written from.
        if is_screenplay
            && let Some((_, _, input_segment)) = &state
            && read.is_unchanged(conn, input_segment)?
        {
            continue;
        }
        // What the AI wrote since is not a change of the writer's. Anything
        // lasting in it reaches this scene through story memory.
        if is_screenplay
            && let Some((revision, _, _)) = &state
            && was_generated(conn, revision)?
        {
            continue;
        }
        let (current_revision_event_id, reason) = match state {
            Some((revision, false, _)) => {
                let current = parse_event(&revision)?;
                if current == binding.target_revision_event_id {
                    continue;
                }
                (Some(current), ScriptImpactReason::Changed)
            }
            _ => (None, ScriptImpactReason::Deleted),
        };
        let input_excerpt = match &dependency.target {
            SemanticDependencyEndpoint::ScriptBlock { block_id } => conn.query_row(
                "SELECT f.new_text FROM object_revisions r JOIN object_revision_fields f ON f.revision_id = r.id
                 WHERE r.object_kind = 'script_block' AND r.object_id = ?1 AND r.change_event_id = ?2 AND f.field_key = 'text'",
                params![block_id.as_str(), binding.target_revision_event_id.0.to_string()], |row| row.get::<_, Option<String>>(0)).optional()?.flatten()
                .map(|text| text.chars().take(120).collect()),
            SemanticDependencyEndpoint::StoryArcField { .. } => crate::story_arc_lineage::excerpt(
                conn, &dependency.target, binding.target_revision_event_id)?,
            SemanticDependencyEndpoint::BibleField { .. } => crate::bible_field_lineage::excerpt(
                conn, &dependency.target, binding.target_revision_event_id)?,
            SemanticDependencyEndpoint::BibleNode { .. } => crate::bible_node_name_lineage::excerpt(
                conn, &dependency.target, binding.target_revision_event_id)?,
            SemanticDependencyEndpoint::BibleEdge { .. } => crate::bible_relationship_lineage::excerpt(
                conn, &dependency.target, binding.target_revision_event_id)?,
            _ => None,
        };
        causes.push(ScriptImpactCause {
            dependency_id: dependency.id,
            input: dependency.target,
            consumed_revision_event_id: binding.target_revision_event_id,
            current_revision_event_id,
            reason,
            input_excerpt,
        });
    }
    if let Some(cause) = crate::bible_context_scope::cause(conn, generation_event_id, segment)? {
        causes.push(cause);
    }
    if let Some(cause) = crate::timeline_notes_lineage::impact(conn, generation_event_id, segment)?
    {
        causes.push(cause);
    }
    if let Some(cause) = crate::timeline_arc_membership::impact(conn, generation_event_id, segment)?
    {
        causes.push(cause);
    }
    causes.extend(crate::timeline_title_lineage::impact(
        conn,
        generation_event_id,
    )?);
    causes.extend(crate::ancestor_notes_lineage::impact(
        conn,
        generation_event_id,
    )?);
    causes.extend(crate::arc_description_applicability::impact(
        conn,
        generation_event_id,
        segment,
    )?);
    let story = match story {
        Some(story) => story_causes(conn, segment, generation_event_id, story)?,
        None => Vec::new(),
    };
    let kept = crate::script_scene_keep::kept(conn, segment, generation_event_id)?;
    let mut review_keys = Vec::new();
    let mut open = |key: String| {
        let open = !kept.contains(&key);
        if open {
            review_keys.push(key);
        }
        open
    };
    causes.retain(|cause| open(cause_key(cause)));
    let story: Vec<StoryImpactCause> = story
        .into_iter()
        .filter_map(|(key, cause)| open(key).then_some(cause))
        .collect();
    Ok(Some(ScriptImpactProjection {
        generation_event_id,
        output_block_id: Some(
            eidetic_core::contracts::ScriptBlockId::new(block)
                .map_err(|error| HistoryStoreError::InvalidValue(error.to_string()))?,
        ),
        lineage_available,
        fact_edit,
        needs_review: !review_keys.is_empty(),
        causes,
        story,
        review_keys,
    }))
}

/// The screenplay a scene was written from.
struct ScreenplayRead(Vec<ScriptContextBlock>);

impl ScreenplayRead {
    fn load(conn: &Connection, generation: ChangeEventId) -> Result<Self, HistoryStoreError> {
        let inputs = crate::script_context_scope::recorded_inputs(conn, generation)?;
        Ok(Self(inputs.unwrap_or_default()))
    }

    /// Whether a segment has the same words, in the same elements and at the
    /// same time, whatever happened to it in between.
    fn is_unchanged(&self, conn: &Connection, segment: &str) -> Result<bool, HistoryStoreError> {
        let mut read = self
            .0
            .iter()
            .filter(|input| input.segment_id.as_str() == segment)
            .peekable();
        let Some(first) = read.peek().copied() else {
            return Ok(false);
        };
        let place = conn
            .query_row(
                "SELECT s.start_ms, s.end_ms FROM script_segments s
                 JOIN script_documents d ON d.id = s.document_id
                 WHERE s.id = ?1 AND s.deleted_event_id IS NULL AND d.deleted_event_id IS NULL",
                [segment],
                |row| Ok((row.get::<_, u64>(0)?, row.get::<_, u64>(1)?)),
            )
            .optional()?;
        if place != Some((first.start_ms, first.end_ms)) {
            return Ok(false);
        }
        let mut before = Vec::new();
        for input in read {
            let Some(kind) = &input.block_kind else {
                return Ok(false);
            };
            add_elements(&mut before, kind, &input.text);
        }
        let mut now = Vec::new();
        for block in crate::script_store::load_blocks(conn, &first.segment_id)? {
            add_elements(&mut now, &block.block.block_kind, &block.block.text);
        }
        Ok(before == now)
    }
}

/// An AI passage is one block until the writer edits it, and one for each
/// element after that. Compared as elements, both are the same screenplay.
fn add_elements(elements: &mut Vec<(ScriptBlockKind, String)>, kind: &ScriptBlockKind, text: &str) {
    if *kind == ScriptBlockKind::Action {
        let read = eidetic_core::script::fountain::read_passage(text);
        elements.extend(read.into_iter().map(|part| (part.kind, part.text)));
    } else if !text.trim().is_empty() {
        elements.push((kind.clone(), text.trim().to_owned()));
    }
}

fn was_generated(conn: &Connection, event: &str) -> Result<bool, HistoryStoreError> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM script_generations WHERE event_id = ?1)",
        [event],
        |row| row.get(0),
    )?)
}

/// A further change to the same input is another cause.
fn cause_key(cause: &ScriptImpactCause) -> String {
    let now = cause
        .current_revision_event_id
        .map_or_else(|| "gone".to_owned(), |event| event.0.to_string());
    format!("{}@{now}", cause.dependency_id.as_str())
}

fn story_causes(
    conn: &Connection,
    segment: &ScriptSegmentId,
    generation: ChangeEventId,
    story: &StoryImpacts<'_>,
) -> Result<Vec<KeyedCause>, HistoryStoreError> {
    let Some((node, text)) = conn
        .query_row(
            "SELECT s.source_node_id, (SELECT group_concat(b.text, char(10)) FROM script_blocks b
                 WHERE b.segment_id = s.id AND b.deleted_event_id IS NULL)
             FROM script_segments s WHERE s.id = ?1",
            [segment.as_str()],
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                ))
            },
        )
        .optional()?
    else {
        return Ok(Vec::new());
    };
    match node {
        Some(node) => story.since(&node, generation, &text.unwrap_or_default()),
        None => Ok(Vec::new()),
    }
}

fn parse_event(value: &str) -> Result<ChangeEventId, HistoryStoreError> {
    uuid::Uuid::parse_str(value)
        .map(ChangeEventId)
        .map_err(|error| HistoryStoreError::InvalidId(error.to_string()))
}
