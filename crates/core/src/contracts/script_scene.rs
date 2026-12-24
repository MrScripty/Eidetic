//! Commands sent by the page editor. One command replaces the screenplay of a
//! whole scene, so a writer's paragraph split, merge or retype is one saved
//! change instead of several that could half succeed.
use serde::{Deserialize, Serialize};

use super::{ChangeEventId, ScriptBlockId, ScriptBlockKind, ScriptDocumentId};
use crate::timeline::node::NodeId;

/// A saved block, exactly as the editor last read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneBlockRef {
    pub block_id: ScriptBlockId,
    pub revision_event_id: ChangeEventId,
}

/// A screenplay element as it should be saved. An absent `block_id` asks the
/// backend to assign one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneBlockDraft {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_id: Option<ScriptBlockId>,
    pub block_kind: ScriptBlockKind,
    pub text: String,
}

/// Replace one scene's screenplay. `expected_blocks` lists every saved block of
/// the scene in script order; any difference means the draft is out of date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviseSceneCommand {
    pub document_id: ScriptDocumentId,
    pub source_node_id: NodeId,
    pub expected_blocks: Vec<SceneBlockRef>,
    pub blocks: Vec<SceneBlockDraft>,
}

/// Divide a scene where the writer started a new one. The original clip keeps
/// its identity, notes and leading text. `new_blocks` move to a new clip that
/// takes the end of its time range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartSceneCommand {
    pub document_id: ScriptDocumentId,
    pub source_node_id: NodeId,
    pub new_node_id: NodeId,
    pub new_node_name: String,
    pub expected_blocks: Vec<SceneBlockRef>,
    pub blocks: Vec<SceneBlockDraft>,
    pub new_blocks: Vec<SceneBlockDraft>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_fields_and_types_are_rejected() {
        let value = serde_json::json!({
            "document_id": "script.document.main",
            "source_node_id": uuid::Uuid::nil(),
            "expected_blocks": [],
            "blocks": [{"block_kind": "dialogue", "text": "  Exact — 雨.\n"}],
        });
        let command: ReviseSceneCommand = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(command.blocks[0].block_id, None);
        assert_eq!(serde_json::to_value(&command).unwrap(), value);

        let mut unknown = value.clone();
        unknown["blocks"][0]["provenance"] = "ai_generated".into();
        assert!(serde_json::from_value::<ReviseSceneCommand>(unknown).is_err());
        let mut invented = value;
        invented["blocks"][0]["block_kind"] = "monologue".into();
        assert!(serde_json::from_value::<ReviseSceneCommand>(invented).is_err());
    }
}
