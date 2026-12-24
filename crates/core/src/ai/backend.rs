use std::pin::Pin;

use futures::Stream;
use serde::{Deserialize, Serialize};

use crate::contracts::{
    AffectProjection, AiBibleContextProjection, BibleFieldInput, ProjectionEnvelope,
};
use crate::error::Error;
use crate::story::arc::StoryArc;
use crate::timeline::node::{BeatType, NodeId, StoryLevel, StoryNode};
use crate::timeline::structure::EpisodeStructure;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ChildPlanId(String);

impl ChildPlanId {
    pub fn new(value: impl Into<String>) -> Result<Self, ChildPlanContractError> {
        let value = value.into();
        if value.trim().is_empty() {
            return Err(ChildPlanContractError::EmptyIdentifier("ChildPlanId"));
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ChildPlanId {
    type Error = ChildPlanContractError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<ChildPlanId> for String {
    fn from(value: ChildPlanId) -> Self {
        value.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChildPlanContractError {
    #[error("empty identifier for {0}")]
    EmptyIdentifier(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChildPlanStatus {
    Pending,
    Applied,
    Rejected,
}

/// Token-by-token stream of generated text.
pub type GenerateStream = Pin<Box<dyn Stream<Item = Result<String, Error>> + Send>>;

/// Backend-agnostic interface for AI generation.
///
/// Defined in `eidetic-core` so the library can reference it in orchestration
/// logic. Concrete implementations (Ollama, OpenRouter) live in `eidetic-server`.
pub trait AiBackend: Send + Sync {
    /// Generate content for a story node given its notes and context.
    fn generate(
        &self,
        request: GenerateRequest,
    ) -> impl std::future::Future<Output = Result<GenerateStream, Error>> + Send;

    /// React to a user edit and suggest consistency updates to other nodes.
    fn react_to_edit(
        &self,
        edit: EditContext,
    ) -> impl std::future::Future<Output = Result<Vec<ConsistencyUpdate>, Error>> + Send;

    /// Summarize a section for use as context elsewhere.
    fn summarize(
        &self,
        text: &str,
    ) -> impl std::future::Future<Output = Result<String, Error>> + Send;
}

/// Everything the AI needs to generate content for a single story node.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenerateRequest {
    /// Known-empty applicability reads; never description prose consumption.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arc_description_applicability: Option<Vec<crate::contracts::StoryArcFieldInput>>,
    /// Exact nonempty ancestor Notes supplied in the generation prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline_title_inputs: Option<Vec<crate::contracts::TimelineTitleInput>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ancestor_notes_inputs: Option<Vec<crate::contracts::TimelineNotesInput>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arc_inputs: Option<Vec<crate::contracts::StoryArcFieldInput>>,
    /// The node to generate content for (at any level).
    pub target_node: StoryNode,
    /// Arcs tagged on this node.
    pub tagged_arcs: Vec<StoryArc>,
    /// The target's ancestors up to Act level (parent first, root last).
    #[serde(default)]
    pub ancestor_chain: Vec<StoryNode>,
    /// Sibling nodes at the same level (for structural context).
    #[serde(default)]
    pub siblings: Vec<StoryNode>,
    /// Scripts/content from adjacent nodes.
    pub surrounding_context: SurroundingContext,
    /// Target screen time for this node (milliseconds).
    pub time_budget_ms: u64,
    /// Passages of the target scene the user owns, in script order. Core leaves
    /// this empty; the canonical backend read fills it. The AI writes only the
    /// gaps around these passages.
    #[serde(default)]
    pub user_written_anchors: Vec<crate::contracts::ScriptAnchor>,
    pub style_notes: Option<String>,
    pub rag_context: Vec<RagChunk>,
    /// Backend-owned bible graph facts relevant to this request, when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bible_context: Option<ProjectionEnvelope<AiBibleContextProjection>>,
    /// Backend-owned affect constraints relevant to this request, when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub affect_context: Option<ProjectionEnvelope<AffectProjection>>,
    /// Exact authored screenplay evidence, supplied by canonical backend reads.
    /// Some(empty) means the backend queried the canonical source and found none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script_context: Option<Vec<crate::contracts::ScriptContextBlock>>,
    /// Captured with the Bible projection in the same canonical read snapshot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bible_inputs: Option<Vec<crate::contracts::BibleFieldInput>>,
    /// Names actually supplied; absent legacy receipts remain unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bible_node_name_inputs: Option<Vec<crate::contracts::BibleNodeNameInput>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bible_relationship_inputs: Option<Vec<crate::contracts::BibleRelationshipInput>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bible_context_scope: Option<crate::contracts::BibleContextScope>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script_context_scope: Option<crate::contracts::ScriptContextScope>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation_target: Option<crate::contracts::ScriptGenerationTarget>,
}

/// Adjacent node content for context.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SurroundingContext {
    pub preceding_scripts: Vec<String>,
    pub following_scripts: Vec<String>,
    /// Recaps from nodes that temporally precede the target node's start time.
    #[serde(default)]
    pub preceding_recaps: Vec<RecapEntry>,
}

/// A scene recap from a preceding node, including source identification.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecapEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<NodeId>,
    pub arc_name: String,
    pub node_name: String,
    /// End time of the source node (ms), for ordering.
    pub end_time_ms: u64,
    /// The recap text.
    pub recap: String,
}

/// A chunk of reference material retrieved via RAG.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RagChunk {
    pub source: String,
    pub content: String,
    pub relevance_score: f32,
}

/// Context for the edit-reaction pipeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EditContext {
    pub node: StoryNode,
    pub previous_script: String,
    pub new_script: String,
    pub surrounding_context: SurroundingContext,
}

/// A suggested update to a downstream node after a user edit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsistencyUpdate {
    pub target_node_id: NodeId,
    pub original_text: String,
    pub suggested_text: String,
    pub reason: String,
}

/// A single proposed child in a decomposition plan.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChildProposal {
    /// Name for this child node.
    pub name: String,
    /// The hierarchy level of this child (set server-side, not by AI).
    #[serde(default)]
    pub level: Option<StoryLevel>,
    /// Structural beat type (only for Beat-level children).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beat_type: Option<BeatType>,
    /// 1-2 sentence description of what happens.
    pub outline: String,
    /// Relative duration weight (1.0 = normal, 2.0 = twice as long).
    pub weight: f32,
    /// Characters who appear in this child.
    #[serde(default)]
    pub characters: Vec<String>,
    /// Scene heading location.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    /// Props that are involved.
    #[serde(default)]
    pub props: Vec<String>,
}

/// Original resolved Bible evidence supplied to a child-planning provider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChildPlanBibleContext {
    pub context: ProjectionEnvelope<AiBibleContextProjection>,
    /// Exact untimed baseline inputs; snapshots and unresolved fields stay in context.
    pub inputs: Vec<BibleFieldInput>,
}

/// Pending proposal and the original canonical evidence supplied to its provider.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChildPlan {
    pub id: ChildPlanId,
    pub parent_node_id: NodeId,
    pub target_child_level: StoryLevel,
    pub children: Vec<ChildProposal>,
    /// Exact saved screenplay supplied to this proposal; absent on legacy plans.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script_context: Option<Vec<crate::contracts::ScriptContextBlock>>,
    /// Original resolved Bible evidence. Absence means legacy unknown custody.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bible_context: Option<ChildPlanBibleContext>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChildPlanRecord {
    pub plan: ChildPlan,
    pub status: ChildPlanStatus,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChildPlanListProjection {
    pub plans: Vec<ChildPlanRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RejectChildPlanCommand {
    pub plan_id: ChildPlanId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Everything the AI needs to plan children for a parent node.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenerateChildrenRequest {
    /// The parent node to decompose.
    pub parent_node: StoryNode,
    /// What level of children to generate.
    pub target_child_level: StoryLevel,
    /// Arcs tagged on this node.
    pub tagged_arcs: Vec<StoryArc>,
    /// Content from adjacent nodes.
    pub surrounding_context: SurroundingContext,
    /// Episode structure (act segments, commercial breaks). Included for
    /// Premise → Act decomposition so the AI knows the expected act layout.
    #[serde(default)]
    pub episode_structure: Option<EpisodeStructure>,
    /// Backend-owned bible graph facts relevant to this decomposition, when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bible_context: Option<ProjectionEnvelope<AiBibleContextProjection>>,
    /// Backend-owned affect constraints relevant to this decomposition, when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub affect_context: Option<ProjectionEnvelope<AffectProjection>>,
    /// Canonical screenplay evidence for decomposition, with source revisions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script_context: Option<Vec<crate::contracts::ScriptContextBlock>>,
}

/// Everything the AI needs to infer a parent from children.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenerateUpwardRequest {
    /// The children to infer a parent from.
    pub children: Vec<StoryNode>,
    /// What level to generate at.
    pub target_parent_level: StoryLevel,
    /// Arcs tagged on the children.
    pub tagged_arcs: Vec<StoryArc>,
}
