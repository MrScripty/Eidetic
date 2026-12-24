//! Why the AI did not write a scene. The kind lets the interface say what to do
//! next; the message holds the particulars.
use serde::Serialize;

use crate::backend_error::BackendError;
use crate::history_store::HistoryStoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GenerationProblemKind {
    /// No note, and no line of the writer's.
    NothingToGoOn,
    Locked,
    /// The AI is already writing.
    Busy,
    /// The scene, or something it rests on, changed while it was written.
    StoryChanged,
    /// The notes, lines and facts do not fit in the model's context.
    TooLarge,
    /// The model server cannot be reached, or stopped or refused.
    ModelUnavailable,
    /// The model sent nothing.
    NoAnswer,
    /// The draft could not be placed around the writer's lines.
    DraftRejected,
    /// The writer stopped it, or closed the project.
    Stopped,
    Failed,
}

impl GenerationProblemKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NothingToGoOn => "nothing_to_go_on",
            Self::Locked => "locked",
            Self::Busy => "busy",
            Self::StoryChanged => "story_changed",
            Self::TooLarge => "too_large",
            Self::ModelUnavailable => "model_unavailable",
            Self::NoAnswer => "no_answer",
            Self::DraftRejected => "draft_rejected",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GenerationProblem {
    pub kind: GenerationProblemKind,
    pub message: String,
}

impl GenerationProblem {
    pub fn new(kind: GenerationProblemKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub(crate) fn failed(message: impl Into<String>) -> Self {
        Self::new(GenerationProblemKind::Failed, message)
    }

    /// The model server's own words. Some servers refuse a long prompt instead
    /// of saying beforehand how much they hold.
    pub(crate) fn from_model(message: impl Into<String>) -> Self {
        let message = message.into();
        let lower = message.to_lowercase();
        let too_large = lower.contains("context")
            && ["exceed", "too long", "too large", "maximum"]
                .iter()
                .any(|word| lower.contains(word));
        let kind = if too_large {
            GenerationProblemKind::TooLarge
        } else {
            GenerationProblemKind::ModelUnavailable
        };
        Self::new(kind, message)
    }
}

/// A check that the scene can still be saved refuses with `InvalidValue`; any
/// other error is a fault.
impl From<HistoryStoreError> for GenerationProblem {
    fn from(error: HistoryStoreError) -> Self {
        match error {
            // The words alone, without the name of the error.
            HistoryStoreError::InvalidValue(message) => {
                Self::new(GenerationProblemKind::StoryChanged, message)
            }
            other => Self::failed(other.to_string()),
        }
    }
}

impl From<GenerationProblem> for BackendError {
    fn from(problem: GenerationProblem) -> Self {
        Self::Generation(problem)
    }
}

impl From<BackendError> for GenerationProblem {
    fn from(error: BackendError) -> Self {
        match error {
            BackendError::Generation(problem) => problem,
            other => Self::failed(other.message()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_that_refuses_a_long_prompt_is_not_called_offline() {
        for (message, kind) in [
            (
                "llama.cpp returned 400 Bad Request: the request exceeds the available context size",
                GenerationProblemKind::TooLarge,
            ),
            (
                "llama.cpp request failed: connection refused",
                GenerationProblemKind::ModelUnavailable,
            ),
        ] {
            assert_eq!(GenerationProblem::from_model(message).kind, kind);
        }
    }

    #[test]
    fn a_refused_late_draft_says_why_without_the_name_of_the_error() {
        let refused = HistoryStoreError::InvalidValue("this scene changed".into());
        assert_eq!(
            GenerationProblem::from(refused),
            GenerationProblem::new(GenerationProblemKind::StoryChanged, "this scene changed")
        );
    }

    #[test]
    fn the_wire_form_is_the_name() {
        let kind = GenerationProblemKind::NothingToGoOn;
        assert_eq!(serde_json::to_value(kind).unwrap(), kind.as_str());
    }
}
