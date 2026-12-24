use crate::ai::backend::SurroundingContext;
use crate::timeline::Timeline;
use crate::timeline::node::{NodeId, StoryNode};

/// Default context window: number of sibling nodes before and after to include.
const CONTEXT_WINDOW: usize = 2;

/// Gather surrounding content from sibling nodes (same parent, same level).
///
/// Looks at up to `CONTEXT_WINDOW` siblings before and after the target,
/// collecting any generated or user-refined content.
pub fn gather_surrounding_context(timeline: &Timeline, node_id: NodeId) -> SurroundingContext {
    let Ok(node) = timeline.node(node_id) else {
        return SurroundingContext::default();
    };

    let siblings = timeline.siblings_of(node_id);

    // Find where the target node would sit chronologically among siblings.
    let target_start = node.time_range.start_ms;

    // Split siblings into before and after by time.
    let preceding: Vec<&StoryNode> = siblings
        .iter()
        .filter(|s| s.time_range.start_ms < target_start)
        .copied()
        .collect();

    let following: Vec<&StoryNode> = siblings
        .iter()
        .filter(|s| s.time_range.start_ms > target_start)
        .copied()
        .collect();

    // Take the last CONTEXT_WINDOW preceding and first CONTEXT_WINDOW following.
    let preceding_scripts = preceding
        .iter()
        .rev()
        .take(CONTEXT_WINDOW)
        .rev()
        .filter_map(|n| best_text(n))
        .collect();

    let following_scripts = following
        .iter()
        .take(CONTEXT_WINDOW)
        .filter_map(|n| best_text(n))
        .collect();

    SurroundingContext {
        preceding_scripts,
        following_scripts,
    }
}

/// Return the script/outline content for a node, if any.
pub fn best_text(node: &StoryNode) -> Option<String> {
    if node.content.content.is_empty() {
        None
    } else {
        Some(node.content.content.clone())
    }
}

/// Return the best available context for a node:
/// text if available, otherwise notes (outline from planning).
pub fn best_text_or_outline(node: &StoryNode) -> Option<String> {
    best_text(node).or_else(|| {
        let notes = &node.content.notes;
        if notes.trim().is_empty() {
            None
        } else {
            let type_label = node
                .beat_type
                .as_ref()
                .map(|bt| format!("{:?}", bt))
                .unwrap_or_else(|| node.level.to_string());
            Some(format!(
                "[OUTLINE: {} ({})]\n{}",
                node.name, type_label, notes
            ))
        }
    })
}
