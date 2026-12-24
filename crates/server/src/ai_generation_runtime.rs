use std::path::PathBuf;

use eidetic_core::ai::backend::{GenerateRequest, RagChunk};
use eidetic_core::contracts::{
    BibleNodeNameInput, CommandEnvelope, CommandId, GenerateScriptBlockCommand, SceneMemoryInput,
    ScriptAnchor, ScriptBlock, ScriptContextBlock, ScriptDocumentId, ScriptGenerationTarget,
    ScriptSegmentStatus, ScriptSpanProvenance, SetScriptBlockCommand, StoryFactStamp,
    StoryReliance,
};
use eidetic_core::timeline::node::{ContentStatus, NodeId, StoryLevel};
use futures::StreamExt;
use uuid::Uuid;

use crate::agent_loop::{End, service as planning};
use crate::ai_backends::Backend;
use crate::embeddings::{Embedding, EmbeddingClient};
use crate::generation_problem::{GenerationProblem, GenerationProblemKind};
use crate::history_store::HistoryStoreError;
use crate::prompt_format::{ChatPrompt, build_chat_prompt};
use crate::scene_prompt;
use crate::script_document_command::{self, ScriptDocumentCommandError};
use crate::script_gap_output::{self, GapPreview, GapRejection};
use crate::script_scene_layout::{self, SceneLayout};
use crate::state::{AppState, ServerEvent};
use crate::story_memory::plan::PlannedScene;
use crate::timeline_node_store;

#[derive(Default)]
struct GenerationInputs {
    arc_description_applicability: Option<Vec<eidetic_core::contracts::StoryArcFieldInput>>,
    timeline_title_inputs: Option<Vec<eidetic_core::contracts::TimelineTitleInput>>,
    ancestor_notes_inputs: Option<Vec<eidetic_core::contracts::TimelineNotesInput>>,
    arc_inputs: Option<Vec<eidetic_core::contracts::StoryArcFieldInput>>,
    script_inputs: Option<Vec<ScriptContextBlock>>,
    bible_inputs: Option<Vec<eidetic_core::contracts::BibleFieldInput>>,
    bible_node_name_inputs: Option<Vec<eidetic_core::contracts::BibleNodeNameInput>>,
    bible_relationship_inputs: Option<Vec<eidetic_core::contracts::BibleRelationshipInput>>,
    bible_context_scope: Option<eidetic_core::contracts::BibleContextScope>,
    script_context_scope: Option<eidetic_core::contracts::ScriptContextScope>,
    target_binding: Option<eidetic_core::contracts::ScriptGenerationTarget>,
    /// Story memory's side of a scene or beat.
    story: Option<SceneMemoryInput>,
    session_id: Option<Uuid>,
}

impl GenerationInputs {
    fn anchors(&self) -> &[ScriptAnchor] {
        self.target_binding
            .as_ref()
            .and_then(|target| target.scene.as_ref())
            .map_or(&[], |scene| &scene.anchors)
    }
}

/// One more try for an answer that does not follow the gap format. Transport
/// errors, refused targets and saved results are never retried.
const GAP_FORMAT_RETRIES: usize = 1;

/// A complete answer that cannot be placed around the writer's text. Nothing
/// was saved and the generation is still running.
struct RejectedDraft {
    reason: GapRejection,
    inputs: GenerationInputs,
}

pub(crate) async fn mark_node_generating(
    state: &AppState,
    project_path: PathBuf,
    node_id: NodeId,
    node_uuid: Uuid,
) {
    if let Err(error) =
        persist_node_content_status(project_path, node_id, ContentStatus::Generating).await
    {
        tracing::warn!("Failed to persist generating status for node {node_uuid}: {error}");
    }
    {
        let mut project_guard = state.project.lock();
        if let Some(project) = project_guard.as_mut()
            && let Ok(node) = project.timeline.node_mut(node_id)
        {
            node.content.status = ContentStatus::Generating;
        }
    }
    let _ = state
        .events_tx
        .send(ServerEvent::NodeUpdated { node_id: node_uuid });
}

/// Write one node and announce how it ended, which is also returned.
pub(crate) async fn run_generation(
    state: AppState,
    project_path: PathBuf,
    node_uuid: Uuid,
    mut request: GenerateRequest,
    retrieval_scope: Uuid,
    session_id: Uuid,
) -> Result<(), GenerationProblem> {
    let node_id = NodeId(node_uuid);
    crate::ai_service::read_served_context(&state).await;
    let config = state.writing_config();
    let backend = Backend::from_config(&config);

    attach_rag_context(
        &state,
        &config,
        &project_path,
        retrieval_scope,
        &mut request,
    )
    .await;
    let prepared = if scene_prompt::writes_prose(request.target_node.level) {
        prepare_prose(&state, &config, &project_path, &mut request, session_id).await
    } else {
        Ok((build_chat_prompt(&request), None))
    };
    let (first_prompt, story) = match prepared {
        Ok(prepared) => prepared,
        Err(problem) => {
            return Err(handle_generation_failure(
                &state,
                project_path,
                node_id,
                node_uuid,
                problem,
            )
            .await);
        }
    };
    let mut inputs = GenerationInputs {
        story,
        arc_description_applicability: request.arc_description_applicability,
        timeline_title_inputs: request.timeline_title_inputs,
        ancestor_notes_inputs: request.ancestor_notes_inputs,
        arc_inputs: request.arc_inputs,
        script_inputs: request.script_context,
        bible_node_name_inputs: request.bible_node_name_inputs,
        bible_relationship_inputs: request.bible_relationship_inputs,
        bible_inputs: request.bible_inputs,
        bible_context_scope: request.bible_context_scope,
        script_context_scope: request.script_context_scope,
        target_binding: request.generation_target,
        session_id: Some(session_id),
    };
    let mut retry = None;
    for attempt in 0..=GAP_FORMAT_RETRIES {
        let prompt = retry.as_ref().unwrap_or(&first_prompt);
        let _ = state.events_tx.send(ServerEvent::GenerationContext {
            node_id: node_uuid,
            system_prompt: prompt.system.clone(),
            user_prompt: prompt.user.clone(),
        });
        let stream = match backend.generate(prompt, &config).await {
            Ok(stream) => stream,
            Err(error) => {
                let problem = GenerationProblem::from_model(error.to_string());
                return Err(handle_generation_failure(
                    &state,
                    project_path,
                    node_id,
                    node_uuid,
                    problem,
                )
                .await);
            }
        };
        let rejected = match finish_generation_stream(
            state.clone(),
            project_path.clone(),
            node_uuid,
            stream,
            inputs,
        )
        .await
        {
            Ok(ended) => return ended,
            Err(rejected) => rejected,
        };
        tracing::warn!(
            "AI answer {} for node {node_uuid} was refused: {}",
            attempt + 1,
            rejected.reason
        );
        // Do not spend a second request on a scene that can no longer accept it.
        let refusal = if attempt == GAP_FORMAT_RETRIES {
            Some(GenerationProblem::new(
                GenerationProblemKind::DraftRejected,
                format!(
                    "The AI's draft could not be fitted around your writing: {}. \
                     Nothing was saved and your screenplay is unchanged. You can generate again.",
                    rejected.reason
                ),
            ))
        } else {
            let story = rejected.inputs.story.as_ref();
            check_target(
                &state,
                &project_path,
                session_id,
                rejected.inputs.target_binding.clone(),
                story.map(|story| (story.scene, story.reliance.clone())),
                Vec::new(),
            )
            .await
            .err()
        };
        if let Some(refusal) = refusal {
            return Err(handle_generation_failure(
                &state,
                project_path,
                node_id,
                node_uuid,
                refusal,
            )
            .await);
        }
        retry = Some(script_gap_output::retry_prompt(
            &first_prompt,
            &rejected.reason,
        ));
        inputs = rejected.inputs;
    }
    unreachable!("the last attempt returns")
}

/// Plan the scene, check that nothing it rests on has moved on meanwhile, and
/// build the one prompt that asks for its prose.
async fn prepare_prose(
    state: &AppState,
    config: &crate::state::AiConfig,
    project_path: &std::path::Path,
    request: &mut GenerateRequest,
    session_id: Uuid,
) -> Result<(ChatPrompt, Option<SceneMemoryInput>), GenerationProblem> {
    let mut plan = None;
    let mut looked_up = Vec::new();
    if config.plan_scenes && request.story_brief.is_some() {
        if let Some((planned, given)) = plan_scene(state, config, project_path, request).await {
            scene_prompt::add_plan(request, &planned);
            looked_up = given;
            plan = Some(planned);
        }
        let reliance = request.story_brief.as_mut().map(|brief| {
            let about = &brief.reliance.about_entries;
            brief.reliance.looked_up = looked_up
                .iter()
                .filter(|given| !about.iter().any(|known| known.fact == given.fact))
                .copied()
                .collect();
            (brief.scene, brief.reliance.clone())
        });
        let entries = plan.as_ref().map_or(&[][..], |plan| &plan.entries);
        let names = check_target(
            state,
            project_path,
            session_id,
            request.generation_target.clone(),
            reliance,
            entries.to_vec(),
        )
        .await?;
        let inputs = request.bible_node_name_inputs.get_or_insert_default();
        for name in names {
            if !inputs.iter().any(|input| input.node_id == name.node_id) {
                inputs.push(name);
            }
        }
    }
    let prompt = scene_prompt::fit(request, scene_prompt::budget(config))
        .map_err(|message| GenerationProblem::new(GenerationProblemKind::TooLarge, message))?;
    let Some(brief) = &request.story_brief else {
        return Ok((prompt, None));
    };
    let mut given = scene_prompt::given(request);
    given.extend(looked_up.iter().map(|fact| fact.fact));
    given.sort_unstable();
    given.dedup();
    let story = SceneMemoryInput {
        scene: brief.scene,
        brief: scene_prompt::brief_text(request),
        given,
        reliance: brief.reliance.clone(),
        plan: plan.map(|planned| planned.plan),
    };
    Ok((prompt, Some(story)))
}

/// Ask what the scene settles. Whatever goes wrong here, the scene can still be
/// written from its brief.
async fn plan_scene(
    state: &AppState,
    config: &crate::state::AiConfig,
    project_path: &std::path::Path,
    request: &GenerateRequest,
) -> Option<(PlannedScene, Vec<StoryFactStamp>)> {
    let target = &request.target_node;
    let beat = (target.level == StoryLevel::Beat).then(|| {
        let notes = match target.content.notes.trim() {
            "" => "it has no note, so go by the writer's lines in it",
            notes => notes,
        };
        format!("Plan only the beat \"{}\" of it: {notes}", target.name)
    });
    let (planned, problem) = match planning::plan_scene(config, project_path, target.id, beat).await
    {
        Ok(planning) => {
            let problem = match &planning.outcome.end {
                End::Finished | End::Cancelled => None,
                End::OutOf(limit) => Some(format!("it ran out of {limit:?}").to_lowercase()),
                End::Failed(reason) => Some(reason.clone()),
            };
            (planning.planned.map(|plan| (plan, planning.given)), problem)
        }
        Err(problem) => (None, Some(problem)),
    };
    if let Some(problem) = &problem {
        tracing::warn!("planning for node {} was cut short: {problem}", target.id.0);
    }
    let lines = |pick: fn(&PlannedScene) -> &Vec<String>| {
        planned
            .as_ref()
            .map(|(plan, _)| pick(plan).clone())
            .unwrap_or_default()
    };
    let _ = state.events_tx.send(ServerEvent::GenerationPlanned {
        node_id: target.id.0,
        settles: lines(|plan| &plan.settles),
        questions: lines(|plan| &plan.leave_out),
        problem,
    });
    planned
}

/// Refuse a scene that can no longer be saved before paying for its prose. Also
/// reads the receipts of the names a plan brought in.
async fn check_target(
    state: &AppState,
    project_path: &std::path::Path,
    session_id: Uuid,
    binding: Option<ScriptGenerationTarget>,
    reliance: Option<(NodeId, StoryReliance)>,
    entries: Vec<String>,
) -> Result<Vec<BibleNodeNameInput>, GenerationProblem> {
    if session_id != *state.project_session_id.lock() {
        return Err(session_changed());
    }
    let path = project_path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let conn = crate::sqlite::open_write_connection(&path)?;
        let tx = conn.unchecked_transaction()?;
        if let Some(binding) = &binding {
            crate::script_generation_target::validate_admission(&tx, binding)?;
        }
        if let Some((scene, reliance)) = &reliance {
            crate::story_memory::plan::check_reliance(&tx, *scene, reliance)?;
        }
        crate::ai_context_projection::capture_names(&tx, &entries)
    })
    .await
    .map_err(|error| GenerationProblem::failed(format!("generation target check failed: {error}")))?
    .map_err(|error: HistoryStoreError| error.into())
}

fn session_changed() -> GenerationProblem {
    GenerationProblem::new(
        GenerationProblemKind::Stopped,
        "generation project session changed; saved screenplay was preserved",
    )
}

async fn finish_generation_stream(
    state: AppState,
    project_path: PathBuf,
    node_uuid: Uuid,
    stream: eidetic_core::ai::backend::GenerateStream,
    inputs: GenerationInputs,
) -> Result<Result<(), GenerationProblem>, RejectedDraft> {
    let node_id = NodeId(node_uuid);
    let mut preview = GapPreview::new(inputs.anchors());
    let full_text = match stream_generated_text(stream, |token, tokens_generated| {
        let _ = state.events_tx.send(ServerEvent::GenerationProgress {
            node_id: node_uuid,
            token: preview.push(&token),
            tokens_generated,
        });
    })
    .await
    {
        Ok(text) => text,
        Err(error) => {
            let problem = GenerationProblem::from_model(error.to_string());
            return Ok(Err(handle_generation_failure(
                &state,
                project_path,
                node_id,
                node_uuid,
                problem,
            )
            .await));
        }
    };
    if full_text.trim().is_empty() {
        let problem =
            GenerationProblem::new(GenerationProblemKind::NoAnswer, "AI produced no output");
        return Ok(Err(handle_generation_failure(
            &state,
            project_path,
            node_id,
            node_uuid,
            problem,
        )
        .await));
    }
    let gap_texts = if inputs.anchors().is_empty() {
        vec![crate::script_scene_layout::without_outer_blank_lines(&full_text).to_owned()]
    } else {
        match script_gap_output::parse_gaps(&full_text, inputs.anchors()) {
            Ok(gap_texts) => gap_texts,
            Err(reason) => return Err(RejectedDraft { reason, inputs }),
        }
    };

    Ok(persist_successful_generation(state, project_path, node_uuid, gap_texts, inputs).await)
}

async fn attach_rag_context(
    state: &AppState,
    config: &crate::state::AiConfig,
    project_path: &std::path::Path,
    scope: Uuid,
    request: &mut GenerateRequest,
) {
    request.rag_context.clear();
    {
        let store = state.vector_store.lock();
        if scope != store.scope() || store.is_empty() {
            return;
        }
    }
    let embed_client =
        EmbeddingClient::new(&config.base_url, crate::state::constants::EMBEDDING_MODEL);
    // Without a note, the writer's own lines say what the scene is about.
    let about = match request.target_node.content.notes.trim() {
        "" => request
            .user_written_anchors
            .iter()
            .map(|anchor| anchor.text.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        notes => notes.to_owned(),
    };
    match embed_client.embed(&about).await {
        Ok(query_embedding) => {
            attach_rag_embedding(state, project_path, scope, &query_embedding, request)
        }
        Err(_) => tracing::warn!("Reference retrieval unavailable: query embedding failed"),
    }
}

/// Final publication boundary after external model I/O. The request carries the
/// epoch captured at admission, rather than choosing a new epoch when scheduled.
fn attach_rag_embedding(
    state: &AppState,
    project_path: &std::path::Path,
    scope: Uuid,
    query_embedding: &Embedding,
    request: &mut GenerateRequest,
) {
    request.rag_context.clear();
    let config = state.ai_config.lock().clone();
    let current_client =
        EmbeddingClient::new(&config.base_url, crate::state::constants::EMBEDDING_MODEL);
    if query_embedding.identity != current_client.identity() {
        return;
    }
    let guard = state.project.lock();
    let Some(project) = guard.as_ref() else {
        return;
    };
    if state.project_database.active_path().as_deref() != Some(project_path) {
        return;
    }
    let store = state.vector_store.lock();
    request.rag_context = store
        .search(
            scope,
            &project.references,
            query_embedding,
            crate::state::constants::RAG_TOP_K,
        )
        .into_iter()
        .map(|(chunk, score)| RagChunk {
            source: chunk.document_name.clone(),
            content: chunk.content.clone(),
            relevance_score: score,
        })
        .collect();
}

async fn stream_generated_text(
    mut stream: eidetic_core::ai::backend::GenerateStream,
    mut on_token: impl FnMut(String, usize),
) -> Result<String, eidetic_core::Error> {
    let mut full_text = String::new();
    let mut tokens_generated: usize = 0;

    while let Some(item) = stream.next().await {
        let token = item?;
        full_text.push_str(&token);
        tokens_generated += 1;
        on_token(token, tokens_generated);
    }
    Ok(full_text)
}

/// Put the node back, announce the problem and hand it on.
async fn handle_generation_failure(
    state: &AppState,
    project_path: PathBuf,
    node_id: NodeId,
    node_uuid: Uuid,
    problem: GenerationProblem,
) -> GenerationProblem {
    tracing::error!(
        "AI generation failed for node {node_uuid}: {}",
        problem.message
    );
    restore_generation_status(state, project_path, node_id, node_uuid).await;
    announce_problem(state, node_uuid, &problem);
    state.generating.lock().remove(&node_uuid);
    problem
}

pub(crate) fn announce_problem(state: &AppState, node_id: Uuid, problem: &GenerationProblem) {
    let _ = state.events_tx.send(ServerEvent::GenerationError {
        node_id,
        error: problem.message.clone(),
        reason: problem.kind,
    });
}

async fn restore_generation_status(
    state: &AppState,
    path: PathBuf,
    node_id: NodeId,
    node_uuid: Uuid,
) {
    // Failed/refused output cannot demote an existing saved screenplay to NotesOnly.
    let result = tokio::task::spawn_blocking(move || {
        let mut conn = crate::sqlite::open_write_connection(&path)?;
        let tx = conn.transaction()?;
        let status = timeline_node_store::restore_node_content_status(&tx, node_id)?;
        tx.commit()?;
        Ok::<_, HistoryStoreError>(status)
    })
    .await;
    match result {
        Ok(Ok(Some(status))) => {
            set_project_node_status(state, node_id, status);
        }
        Ok(Ok(None)) => {}
        other => tracing::warn!("Failed to restore generation status for {node_uuid}: {other:?}"),
    }
    let _ = state
        .events_tx
        .send(ServerEvent::NodeUpdated { node_id: node_uuid });
}

async fn persist_successful_generation(
    state: AppState,
    project_path: PathBuf,
    node_uuid: Uuid,
    gap_texts: Vec<String>,
    inputs: GenerationInputs,
) -> Result<(), GenerationProblem> {
    let node_id = NodeId(node_uuid);
    // External I/O holds no session lock. Completion keeps the existing gate
    // through canonical persistence/publication and refuses a replaced session.
    let session = state.project_session_gate.clone().lock_owned().await;
    if state.project_database.active_path().as_ref() != Some(&project_path)
        || inputs
            .session_id
            .is_some_and(|id| id != *state.project_session_id.lock())
    {
        let problem = session_changed();
        announce_problem(&state, node_uuid, &problem);
        state.generating.lock().remove(&node_uuid);
        return Err(problem);
    }
    let settles_facts = inputs
        .story
        .as_ref()
        .is_some_and(|story| story.plan.is_some());
    if let Err(problem) =
        persist_generated_scene(project_path.clone(), node_uuid, gap_texts, inputs).await
    {
        return Err(
            handle_generation_failure(&state, project_path, node_id, node_uuid, problem).await,
        );
    }
    set_project_node_status(&state, node_id, ContentStatus::HasContent);
    let _ = state
        .events_tx
        .send(ServerEvent::GenerationComplete { node_id: node_uuid });
    let _ = state
        .events_tx
        .send(ServerEvent::NodeUpdated { node_id: node_uuid });
    let _ = state.events_tx.send(ServerEvent::ScriptChanged);
    if settles_facts {
        let _ = state.events_tx.send(ServerEvent::BibleChanged);
    }
    state.trigger_save();
    drop(session);
    state.generating.lock().remove(&node_uuid);
    Ok(())
}

pub(crate) fn set_project_node_status(state: &AppState, node_id: NodeId, status: ContentStatus) {
    let mut project_guard = state.project.lock();
    if let Some(project) = project_guard.as_mut()
        && let Ok(node) = project.timeline.node_mut(node_id)
    {
        node.content.status = status;
    }
}

#[derive(Debug, Clone)]
struct GeneratedScriptMetadata {
    project_name: String,
    start_ms: u64,
    end_ms: u64,
}

/// Save the assembled scene with everything it rests on and settles.
async fn persist_generated_scene(
    project_path: PathBuf,
    node_uuid: Uuid,
    gap_texts: Vec<String>,
    inputs: GenerationInputs,
) -> Result<(), GenerationProblem> {
    tokio::task::spawn_blocking(move || {
        let mut conn = crate::sqlite::open_write_connection(&project_path)
            .map_err(|error| GenerationProblem::failed(error.to_string()))?;
        let node = crate::timeline_node_store::load_node_ancestor_stack(&conn, NodeId(node_uuid))?
            .into_iter()
            .find(|node| node.id.0 == node_uuid)
            .ok_or_else(|| {
                GenerationProblem::new(
                    GenerationProblemKind::StoryChanged,
                    "generation target no longer exists",
                )
            })?;
        let metadata = GeneratedScriptMetadata {
            project_name: conn
                .query_row("SELECT name FROM project WHERE id=1", [], |row| row.get(0))
                .map_err(|error| GenerationProblem::failed(error.to_string()))?,
            start_ms: node.time_range.start_ms,
            end_ms: node.time_range.end_ms,
        };
        if let Some(binding) = &inputs.target_binding {
            crate::script_generation_target::validate_admission(&conn, binding)?;
        }
        let command_id = Uuid::new_v4();
        let blocks =
            crate::script_store::load_blocks(&conn, &script_scene_layout::segment_id(node.id))?;
        let scene = SceneLayout::read(&blocks)
            .and_then(|layout| layout.assemble(node.id, &gap_texts, command_id))?;
        let command = generated_script_block_command(
            command_id,
            node_uuid,
            metadata,
            scene.primary().clone(),
        )
        .map_err(GenerationProblem::failed)?;
        script_document_command::apply_generated_script_block(
            &mut conn,
            &CommandEnvelope {
                id: command.id,
                payload: GenerateScriptBlockCommand {
                    story: inputs.story,
                    gap_texts: Some(gap_texts),
                    arc_description_applicability: inputs.arc_description_applicability,
                    timeline_title_inputs: inputs.timeline_title_inputs,
                    ancestor_notes_inputs: inputs.ancestor_notes_inputs,
                    arc_inputs: inputs.arc_inputs,
                    target_binding: inputs.target_binding,
                    block: command.payload,
                    script_inputs: inputs.script_inputs,
                    bible_node_name_inputs: inputs.bible_node_name_inputs,
                    bible_relationship_inputs: inputs.bible_relationship_inputs,
                    bible_inputs: inputs.bible_inputs,
                    bible_context_scope: inputs.bible_context_scope,
                    script_context_scope: inputs.script_context_scope,
                },
            },
            0,
        )
        .map_err(|error| match error {
            ScriptDocumentCommandError::Store(error) => error.into(),
            error => GenerationProblem::failed(error.to_string()),
        })?;
        Ok(())
    })
    .await
    .map_err(|error| {
        GenerationProblem::failed(format!("script persistence task failed: {error}"))
    })?
}

async fn persist_node_content_status(
    project_path: PathBuf,
    node_id: NodeId,
    status: ContentStatus,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let conn = crate::sqlite::open_write_connection(&project_path)
            .map_err(|error| error.to_string())?;
        timeline_node_store::update_node_content_status(&conn, node_id, status)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| format!("node status persistence task failed: {error}"))?
}

fn generated_script_block_command(
    command_id: Uuid,
    node_uuid: Uuid,
    metadata: GeneratedScriptMetadata,
    block: ScriptBlock,
) -> Result<CommandEnvelope<SetScriptBlockCommand>, String> {
    Ok(CommandEnvelope {
        id: CommandId(command_id),
        payload: SetScriptBlockCommand {
            document_id: ScriptDocumentId::new("script.document.main")
                .map_err(|error| error.to_string())?,
            document_title: metadata.project_name,
            document_sort_order: 0,
            segment_id: block.segment_id,
            source_node_id: Some(node_uuid.to_string()),
            segment_start_ms: metadata.start_ms,
            segment_end_ms: metadata.end_ms,
            segment_status: ScriptSegmentStatus::Current,
            segment_sort_order: 0,
            block_id: block.id,
            block_kind: block.block_kind,
            text: block.text,
            span_provenance: ScriptSpanProvenance::AiGenerated,
            sort_order: block.sort_order,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ScriptSpanProvenance::AiGenerated;

    #[test]
    fn generated_script_block_command_targets_main_document_with_ai_provenance() {
        let command_id = Uuid::new_v4();
        let node_uuid = Uuid::new_v4();
        let command = generated_script_block_command(
            command_id,
            node_uuid,
            GeneratedScriptMetadata {
                project_name: "Pilot".to_string(),
                start_ms: 1_000,
                end_ms: 5_000,
            },
            SceneLayout::read(&[])
                .unwrap()
                .assemble(
                    NodeId(node_uuid),
                    &["INT. KITCHEN - MORNING\n\nAda enters.".to_string()],
                    command_id,
                )
                .unwrap()
                .primary()
                .clone(),
        )
        .unwrap();

        assert_eq!(command.id, CommandId(command_id));
        assert_eq!(command.payload.document_id.as_str(), "script.document.main");
        assert_eq!(command.payload.document_title, "Pilot");
        assert_eq!(
            command.payload.segment_id.as_str(),
            format!("script.segment.{node_uuid}")
        );
        assert_eq!(
            command.payload.source_node_id.as_deref(),
            Some(node_uuid.to_string().as_str())
        );
        assert_eq!(command.payload.segment_start_ms, 1_000);
        assert_eq!(command.payload.segment_end_ms, 5_000);
        assert_eq!(
            command.payload.block_kind,
            eidetic_core::contracts::ScriptBlockKind::Action
        );
        assert_eq!(command.payload.span_provenance, AiGenerated);
    }
}

#[cfg(test)]
#[path = "ai_generation_stream_tests.rs"]
mod stream_tests;

#[cfg(test)]
#[path = "ai_generation_runtime_tests.rs"]
mod runtime_tests;

#[cfg(test)]
#[path = "reference_retrieval_tests.rs"]
mod reference_retrieval_tests;
