import { savePages } from '$lib/pages/pageSession.svelte.js';
import { confirm } from './confirmation.svelte.js';
import { editorState, getEditorSessionGeneration } from './editor.svelte.js';
import {
  MAIN_SCRIPT_DOCUMENT_ID,
  getCachedScriptDocumentProjection,
} from './scriptDocumentProjection.svelte.js';
import { refreshSelectedNodeEditorProjection } from './selectedNodeEditorProjection.svelte.js';
import {
  applyDeleteTimelineNodeCommand,
  getCachedTimelineRenderProjection,
} from './timelineRenderProjection.svelte.js';

/** Clips that go when this one does: itself and everything inside it. */
function clipsWithin(nodeId: string): Set<string> {
  const clips = getCachedTimelineRenderProjection()?.payload.clips ?? [];
  const within = new Set([nodeId]);
  for (let size = 0; size !== within.size; ) {
    size = within.size;
    for (const clip of clips) {
      if (clip.parent_id && within.has(clip.parent_id)) within.add(clip.node_id);
    }
  }
  return within;
}

/**
 * Delete a clip. When that would take screenplay text with it, ask first.
 * Returns false when the writer keeps the clip.
 */
export async function deleteClip(nodeId: string): Promise<boolean> {
  const session = getEditorSessionGeneration();
  await savePages();
  const within = clipsWithin(nodeId);
  const script = getCachedScriptDocumentProjection({ document_id: MAIN_SCRIPT_DOCUMENT_ID });
  const written = (script?.payload.segments ?? []).filter(
    ({ segment, blocks }) =>
      segment.source_node_id && within.has(segment.source_node_id) && blocks.length > 0,
  ).length;
  if (written > 0) {
    const name = getCachedTimelineRenderProjection()?.payload.clips.find(
      (clip) => clip.node_id === nodeId,
    )?.name;
    const what = written === 1 ? 'its screenplay' : `the screenplay of ${written} scenes`;
    const confirmed = await confirm({
      title: `Delete ${name ? `“${name}”` : 'this clip'}?`,
      message: `This also deletes ${what}. You cannot undo this.`,
      action: 'Delete',
    });
    if (!confirmed) return false;
  }
  if (session !== getEditorSessionGeneration()) return false;
  await applyDeleteTimelineNodeCommand({ node_id: nodeId });
  if (session === getEditorSessionGeneration() && within.has(editorState.selectedNodeId ?? '')) {
    editorState.selectedNodeId = null;
    editorState.selectedLevel = null;
    void refreshSelectedNodeEditorProjection(null).catch(() => {});
  }
  return true;
}
