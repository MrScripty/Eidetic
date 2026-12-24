use eidetic_server::backend_error::BackendError;
use eidetic_server::generation_problem::GenerationProblemKind;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct CommandError {
    kind: &'static str,
    message: String,
    /// Why the AI did not write, for the interface to name the next step.
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
}

impl From<BackendError> for CommandError {
    fn from(error: BackendError) -> Self {
        let reason = match &error {
            BackendError::Generation(problem) => Some(problem.kind.as_str()),
            _ => None,
        };
        let kind = match &error {
            BackendError::NotFound(_) => "not_found",
            BackendError::BadRequest(_) => "bad_request",
            BackendError::Conflict(_) => "conflict",
            BackendError::Internal(_) => "internal",
            BackendError::Generation(problem) => match problem.kind {
                GenerationProblemKind::NothingToGoOn
                | GenerationProblemKind::Locked
                | GenerationProblemKind::TooLarge => "bad_request",
                GenerationProblemKind::Busy | GenerationProblemKind::StoryChanged => "conflict",
                _ => "internal",
            },
        };

        Self {
            kind,
            message: error.message().to_string(),
            reason,
        }
    }
}

impl CommandError {
    pub(crate) fn bad_request(message: impl Into<String>) -> Self {
        Self {
            kind: "bad_request",
            message: message.into(),
            reason: None,
        }
    }

    pub(crate) fn internal(message: impl Into<String>) -> Self {
        Self {
            kind: "internal",
            message: message.into(),
            reason: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::CommandError;
    use eidetic_server::backend_error::BackendError;
    use eidetic_server::generation_problem::{GenerationProblem, GenerationProblemKind};

    #[test]
    fn a_refused_generation_says_why_in_a_form_the_interface_can_act_on() {
        let problem = GenerationProblem::new(GenerationProblemKind::StoryChanged, "It changed.");
        assert_eq!(
            serde_json::to_value(CommandError::from(BackendError::from(problem))).unwrap(),
            serde_json::json!({
                "kind": "conflict",
                "message": "It changed.",
                "reason": "story_changed",
            })
        );
    }

    #[test]
    fn bad_request_error_serializes_transport_shape() {
        let error = CommandError::bad_request("invalid renderer window size");

        assert_eq!(
            serde_json::to_value(error).unwrap(),
            serde_json::json!({
                "kind": "bad_request",
                "message": "invalid renderer window size",
            })
        );
    }

    #[test]
    fn internal_error_serializes_transport_shape() {
        let error = CommandError::internal("renderer unavailable");

        assert_eq!(
            serde_json::to_value(error).unwrap(),
            serde_json::json!({
                "kind": "internal",
                "message": "renderer unavailable",
            })
        );
    }
}
