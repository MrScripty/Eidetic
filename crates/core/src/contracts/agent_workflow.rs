use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The workflow that produced a stored value, such as an affect reading.
/// Saved projects name workflows by this id.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AgentWorkflowId(String);

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("a workflow id cannot be empty")]
pub struct EmptyWorkflowId;

impl AgentWorkflowId {
    pub fn new(value: impl Into<String>) -> Result<Self, EmptyWorkflowId> {
        let value = value.into();
        if value.trim().is_empty() {
            return Err(EmptyWorkflowId);
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for AgentWorkflowId {
    type Error = EmptyWorkflowId;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<AgentWorkflowId> for String {
    fn from(value: AgentWorkflowId) -> Self {
        value.0
    }
}
