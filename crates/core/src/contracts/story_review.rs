//! What the interface shows of story memory, in the writer's words. Handles
//! such as `F31` never appear in any text here; `fact` only names one in a
//! command.
use serde::{Deserialize, Serialize};

use super::{ChangeEventId, ScriptSegmentId, StoryFactKind};
use crate::timeline::node::NodeId;

/// Shown as the choice that takes something out of everyone's hands.
pub const STORY_HELD_BY_NO_ONE: &str = "No one";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorySceneRef {
    pub node_id: NodeId,
    pub title: String,
}

/// Where a statement comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StoryStatementOrigin {
    /// The writer said so in an answer or a correction.
    Writer,
    /// The AI decided it while writing.
    Ai,
    /// A line of the writer's own in the scene.
    Line { text: String },
    /// The scene's note.
    Note,
}

/// How the writer can put something else in a statement's place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoryValueEdit {
    pub kind: StoryFactKind,
    /// Who or what the statement is about, which a change keeps.
    pub about: String,
    pub value: String,
    /// Values to pick from, or to suggest when any text will do.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    pub only_choices: bool,
}

/// One thing the story holds to be true, or is asked to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoryStatement {
    pub fact: u32,
    /// Send it back with a change, which is refused if this is out of date.
    pub event_id: ChangeEventId,
    pub says: String,
    pub origin: StoryStatementOrigin,
    /// The scene it is true from; absent means from the start of the story.
    pub scene: Option<StorySceneRef>,
    pub edit: StoryValueEdit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StoryTouchReason {
    WrittenFromIt,
    Mentions { name: String },
}

/// A written scene that a statement matters to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoryTouchedScene {
    pub scene: StorySceneRef,
    pub reason: StoryTouchReason,
}

/// Something that disagrees with what the story already holds, until the writer
/// decides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoryQuestion {
    pub wants: StoryStatement,
    pub established: Option<StoryStatement>,
    /// False when the established statement has since been changed or removed.
    pub still_established: bool,
    /// Written scenes that would change if the writer accepts it.
    pub scenes: Vec<StoryTouchedScene>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoryQuestionListProjection {
    pub questions: Vec<StoryQuestion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneStatementsProjection {
    pub scene: StorySceneRef,
    pub statements: Vec<StoryStatement>,
}

/// Put another value in a statement's place, in the writer's name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeStoryFactCommand {
    pub fact: u32,
    pub expected_event_id: ChangeEventId,
    pub value: String,
}

/// A statement that changed after a scene was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoryImpactCause {
    /// Absent when the scene was written without knowing anything of the kind.
    pub was: Option<String>,
    /// Absent when nothing took its place.
    pub now: Option<String>,
}

/// The writer has looked and the scene still fits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeepWrittenSceneCommand {
    pub segment_id: ScriptSegmentId,
    pub generation_event_id: ChangeEventId,
    /// The `review_keys` the writer was shown. A change after that asks again.
    pub seen: Vec<String>,
}
