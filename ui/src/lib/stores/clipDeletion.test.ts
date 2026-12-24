import { beforeEach, describe, expect, it, vi } from 'vitest';
import { savePages } from '$lib/pages/pageSession.svelte.js';
import { deleteClip } from './clipDeletion.js';
import { confirm } from './confirmation.svelte.js';
import { editorState, resetEditorState } from './editor.svelte.js';
import { applyDeleteTimelineNodeCommand } from './timelineRenderProjection.svelte.js';

const written = vi.hoisted(() => ({ nodes: [] as string[] }));

vi.mock('$lib/pages/pageSession.svelte.js', () => ({ savePages: vi.fn() }));
vi.mock('./confirmation.svelte.js', () => ({ confirm: vi.fn() }));
vi.mock('./selectedNodeEditorProjection.svelte.js', () => ({
  refreshSelectedNodeEditorProjection: vi.fn().mockResolvedValue(undefined),
}));
vi.mock('./scriptDocumentProjection.svelte.js', () => ({
  MAIN_SCRIPT_DOCUMENT_ID: 'script.document.main',
  getCachedScriptDocumentProjection: () => ({
    payload: {
      segments: written.nodes.map((source_node_id) => ({
        segment: { source_node_id },
        blocks: [{}],
      })),
    },
  }),
}));
vi.mock('./timelineRenderProjection.svelte.js', () => ({
  applyDeleteTimelineNodeCommand: vi.fn(),
  getCachedTimelineRenderProjection: () => ({
    payload: {
      clips: [
        { node_id: 'act', name: 'Act One', parent_id: null },
        { node_id: 'scene-1', name: 'INT. PIER', parent_id: 'act' },
        { node_id: 'scene-2', name: 'INT. CAFE', parent_id: 'act' },
      ],
    },
  }),
}));

beforeEach(() => {
  vi.clearAllMocks();
  resetEditorState();
  written.nodes = [];
  vi.mocked(savePages).mockResolvedValue(true);
});

describe('deleting a clip', () => {
  it('does not ask when no screenplay would be lost', async () => {
    await expect(deleteClip('scene-1')).resolves.toBe(true);
    expect(confirm).not.toHaveBeenCalled();
    expect(applyDeleteTimelineNodeCommand).toHaveBeenCalledWith({ node_id: 'scene-1' });
  });

  it('counts the screenplay inside the clip and keeps everything when refused', async () => {
    written.nodes = ['scene-1', 'scene-2'];
    editorState.selectedNodeId = 'scene-2';
    vi.mocked(confirm).mockResolvedValueOnce(false);
    await expect(deleteClip('act')).resolves.toBe(false);
    expect(confirm).toHaveBeenCalledWith({
      title: 'Delete “Act One”?',
      message: 'This also deletes the screenplay of 2 scenes. You cannot undo this.',
      action: 'Delete',
    });
    expect(applyDeleteTimelineNodeCommand).not.toHaveBeenCalled();
    expect(editorState.selectedNodeId).toBe('scene-2');
  });

  it('clears a selection that was inside the deleted clip', async () => {
    written.nodes = ['scene-1'];
    editorState.selectedNodeId = 'scene-1';
    vi.mocked(confirm).mockResolvedValueOnce(true);
    await expect(deleteClip('act')).resolves.toBe(true);
    expect(editorState.selectedNodeId).toBeNull();
  });

  it('does nothing when another project was opened while asking', async () => {
    written.nodes = ['scene-1'];
    vi.mocked(confirm).mockImplementationOnce(async () => {
      resetEditorState();
      return true;
    });
    await expect(deleteClip('scene-1')).resolves.toBe(false);
    expect(applyDeleteTimelineNodeCommand).not.toHaveBeenCalled();
  });
});
