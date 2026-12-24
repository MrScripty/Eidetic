//! Story facts that hold from one scene to another, and the writer's commands
//! over them. `F31`, `S12` and other handles belong to the agent tools, not here.
use serde::{Deserialize, Serialize};

use super::{BibleGraphNodeId, ChangeEventId, ScriptBlockId};
use crate::timeline::node::NodeId;

/// Longest value a fact may hold. A fact is one clause, not a passage.
pub const STORY_FACT_MAX_CHARS: usize = 200;
/// Most facts one command may record.
pub const STORY_FACT_MAX_BATCH: usize = 10;

macro_rules! text_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$item:meta])* $variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($(#[$item])* $variant),+ }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $text),+ }
            }

            pub fn parse(value: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|item| item.as_str() == value)
            }
        }
    };
}

text_enum! {
    /// What a fact is about. The kind decides what a later fact replaces.
    StoryFactKind {
        Location => "location",
        Holds => "holds",
        Life => "life",
        Health => "health",
        Restraint => "restraint",
        Condition => "condition",
        Appearance => "appearance",
        Knows => "knows",
        Relationship => "relationship",
        Goal => "goal",
        Trait => "trait",
        Event => "event",
    }
}

impl StoryFactKind {
    /// One value per subject: a later value replaces the earlier one.
    pub fn holds_one_value(self) -> bool {
        matches!(
            self,
            Self::Location
                | Self::Life
                | Self::Health
                | Self::Restraint
                | Self::Condition
                | Self::Appearance
        )
    }

    /// Changes as a story moves along, so a later scene may move on from it
    /// without contradicting what the writer set earlier.
    pub fn moves_on(self) -> bool {
        matches!(self, Self::Location | Self::Holds | Self::Restraint)
    }
}

text_enum! {
    /// How someone holds a fact that may not be true.
    StoryFactStance {
        Believes => "believes",
        Claims => "claims",
        Intends => "intends",
    }
}

text_enum! {
    StoryFactSource {
        Writer => "writer",
        Ai => "ai",
        Imported => "imported",
    }
}

text_enum! {
    StoryFactStatus {
        Current => "current",
        /// Waiting for the writer to accept or reject it.
        Question => "question",
        Retired => "retired",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum StoryFactEvidence {
    ScriptBlock { block_id: ScriptBlockId },
    BibleField { field_id: String },
}

/// One fact as given. `from_scene` is where it starts being true; absent means
/// from the start of the story. `stated_scene` is where the script says so,
/// which can be later: a brother mentioned in the last scene was always one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoryFactDraft {
    pub subject: BibleGraphNodeId,
    pub kind: StoryFactKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<BibleGraphNodeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub negated: bool,
    /// Who holds it, when it is a belief, claim or intention and not a fact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holder: Option<BibleGraphNodeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stance: Option<StoryFactStance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_scene: Option<NodeId>,
    /// Order within the starting scene. Absent: after what is already there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_order: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_scene: Option<NodeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stated_scene: Option<NodeId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<StoryFactEvidence>,
}

impl StoryFactDraft {
    pub fn new(subject: BibleGraphNodeId, kind: StoryFactKind, value: impl Into<String>) -> Self {
        Self {
            subject,
            kind,
            object: None,
            value: Some(value.into()),
            negated: false,
            holder: None,
            stance: None,
            from_scene: None,
            from_order: None,
            until_scene: None,
            stated_scene: None,
            evidence: Vec::new(),
        }
    }
}

/// The agent tool call that produced a write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoryFactOrigin {
    pub run_id: String,
    pub turn: u32,
    pub call: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordStoryFactsCommand {
    pub source: StoryFactSource,
    pub facts: Vec<StoryFactDraft>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<StoryFactOrigin>,
}

/// Replace a fact with the writer's version of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviseStoryFactCommand {
    pub fact: u32,
    pub expected_event_id: ChangeEventId,
    pub replacement: StoryFactDraft,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetireStoryFactCommand {
    pub fact: u32,
    pub expected_event_id: ChangeEventId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnswerStoryQuestionCommand {
    pub fact: u32,
    pub expected_event_id: ChangeEventId,
    /// Accepting makes the fact the writer's own, so it wins from its scene on.
    pub accept: bool,
    /// The fact it disagrees with, as the writer read it beside the question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_against_event_id: Option<ChangeEventId>,
}

/// Where a scene happens in the story, when that differs from the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum StoryPlacement {
    Before { scene: NodeId },
    After { scene: NodeId },
    BeforeStory,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetStoryPlacementCommand {
    pub scene: NodeId,
    /// Absent: the scene happens where it is shown.
    #[serde(default)]
    pub placement: Option<StoryPlacement>,
    /// The change that last set this scene's placement, when there was one.
    #[serde(default)]
    pub expected_event_id: Option<ChangeEventId>,
}

/// The facts a scene was written from, so a later change can find it again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordSceneReceiptCommand {
    pub scene: NodeId,
    pub given: Vec<u32>,
}

/// A fact as it stood when it was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoryFactStamp {
    pub fact: u32,
    pub event_id: ChangeEventId,
}

/// What a scene is written on the strength of. A late answer is refused when
/// any of it has changed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoryReliance {
    /// Everyone and everything in the scene.
    pub entries: Vec<BibleGraphNodeId>,
    /// Every fact about them that holds as the scene begins or starts in it.
    pub about_entries: Vec<StoryFactStamp>,
    /// Other facts the model looked up while planning.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub looked_up: Vec<StoryFactStamp>,
}

/// Facts the AI said its scene would settle, checked but not yet stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScenePlan {
    pub run_id: String,
    /// True once the scene is saved.
    pub facts: Vec<StoryFactDraft>,
    /// Disagree with the writer, so the scene was told not to use them.
    pub questions: Vec<StoryFactDraft>,
    /// Facts only the draft being replaced stated, and this plan does not.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retires: Vec<u32>,
}

/// The story memory side of a generated scene, saved in the same change as its
/// text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneMemoryInput {
    /// The scene, or the scene the beat is in.
    pub scene: NodeId,
    /// The brief exactly as the model saw it.
    pub brief: String,
    /// Facts it was shown as true.
    pub given: Vec<u32>,
    pub reliance: StoryReliance,
    /// Absent when no plan was made. Then nothing is recorded or retired.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<ScenePlan>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_the_wire_form_and_unknown_fields_are_refused() {
        for kind in StoryFactKind::ALL {
            assert_eq!(serde_json::to_value(kind).unwrap(), kind.as_str());
            assert_eq!(StoryFactKind::parse(kind.as_str()), Some(*kind));
        }
        let draft = StoryFactDraft::new(
            BibleGraphNodeId::new("mara").unwrap(),
            StoryFactKind::Location,
            "the pier",
        );
        let mut json = serde_json::to_value(&draft).unwrap();
        assert_eq!(
            serde_json::from_value::<StoryFactDraft>(json.clone()).unwrap(),
            draft
        );
        json["at_ms"] = 5.into();
        assert!(serde_json::from_value::<StoryFactDraft>(json).is_err());
    }
}
