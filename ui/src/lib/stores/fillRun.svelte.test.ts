import { beforeEach, expect, it, vi } from 'vitest';
import { getFillStatus, startFill, stopFill } from '$lib/api.js';
import type { FillItem, FillRun } from '$lib/fillTypes.js';
import { savePages } from '$lib/pages/pageSession.svelte.js';
import { fillAction, fillSummary, itemStatus } from '$lib/components/pages/fillText.js';
import {
  appendStreamingToken,
  completeGeneration,
  editorState,
  isWriting,
  resetEditorState,
} from './editor.svelte.js';
import {
  applyFillRun,
  beginFill,
  clearFill,
  endFill,
  fillState,
  refreshFill,
} from './fillRun.svelte.js';

vi.mock('$lib/api.js', () => ({ getFillStatus: vi.fn(), startFill: vi.fn(), stopFill: vi.fn() }));
vi.mock('$lib/pages/pageSession.svelte.js', () => ({ savePages: vi.fn() }));

const item = (name: string, state: FillItem['state'], problem: FillItem['problem'] = null) => ({
  scene: { node_id: name, title: name },
  state,
  problem,
});

function run(items: FillItem[], state: FillRun['state'] = 'running', id = 'run'): FillRun {
  return { id, part: null, within: null, around_my_lines: false, state, items };
}

beforeEach(() => {
  vi.resetAllMocks();
  resetEditorState();
  clearFill();
  vi.mocked(savePages).mockResolvedValue(true);
});

it('saves the page first and does not start with unsaved words', async () => {
  vi.mocked(savePages).mockResolvedValueOnce(false);
  const problem = await beginFill({ within: null, around_my_lines: false });
  expect(problem?.message).toContain('not saved yet');
  expect(startFill).not.toHaveBeenCalled();
});

it('follows the run from scene to scene and streams each into its own place', () => {
  applyFillRun(run([item('a', 'writing'), item('b', 'waiting')]));
  expect(editorState).toMatchObject({ filling: true, streamingNodeId: 'a' });
  appendStreamingToken('a', 'One.', 1);
  completeGeneration('a');
  expect(isWriting()).toBe(true);
  appendStreamingToken('b', 'Two.', 1);
  expect(editorState).toMatchObject({ streamingNodeId: 'b', streamingText: 'Two.' });
  completeGeneration('b');
  applyFillRun(run([item('a', 'written'), item('b', 'written')], 'finished'));
  expect(isWriting()).toBe(false);
  expect(fillState.shown).toBe(true);
});

it('does not go back to the start when events are ahead of the answer', async () => {
  const later = run([item('a', 'written'), item('b', 'writing')]);
  vi.mocked(startFill).mockImplementation(async () => {
    applyFillRun(later);
    return run([item('a', 'waiting'), item('b', 'waiting')]);
  });
  expect(await beginFill({ within: null, around_my_lines: false })).toBeNull();
  expect(fillState.run?.items[0]?.state).toBe('written');
});

it('says why it could not start', async () => {
  vi.mocked(startFill).mockRejectedValue(
    new Error('No unwritten scene here has a note.', { cause: { reason: 'nothing_to_go_on' } }),
  );
  expect(await beginFill({ within: 'act', around_my_lines: false })).toEqual({
    kind: 'nothing_to_go_on',
    message: 'No unwritten scene here has a note.',
  });
  expect(fillState.shown).toBe(false);
});

it('stops once and shows what was kept', async () => {
  applyFillRun(run([item('a', 'written'), item('b', 'writing')]));
  const stopped = run([item('a', 'written'), item('b', 'waiting')], 'stopped');
  vi.mocked(stopFill).mockResolvedValue(stopped);
  await Promise.all([endFill(), endFill()]);
  expect(stopFill).toHaveBeenCalledOnce();
  expect(fillState.stopping).toBe(false);
  expect(fillSummary(stopped)).toBe('Stopped. The AI wrote 1 scene and kept it.');
  expect(itemStatus(stopped.items[1]!, stopped)).toBe('Not reached');
});

it('picks up a run after the window loads again, but not an old result', async () => {
  vi.mocked(getFillStatus).mockResolvedValueOnce(run([item('a', 'written')], 'finished'));
  await refreshFill();
  expect(fillState.shown).toBe(false);
  vi.mocked(getFillStatus).mockResolvedValueOnce(run([item('a', 'writing')]));
  await refreshFill();
  expect(fillState.shown).toBe(true);
  expect(editorState.filling).toBe(true);
});

it('explains every ending and every scene that was left out', () => {
  const skipped = item('c', 'skipped', {
    kind: 'nothing_to_go_on',
    message: 'It has no note and no line of yours.',
  });
  const finished = run([item('a', 'written'), item('b', 'written'), skipped], 'finished');
  expect(fillSummary(finished)).toBe('The AI wrote 2 scenes. 1 was not written.');
  expect(itemStatus(skipped, finished)).toBe('Skipped. It has no note and no line of yours.');
  const gone = item('a', 'failed', { kind: 'model_unavailable', message: 'refused' });
  expect(fillSummary(run([gone], 'halted'))).toBe(
    'No scene was written, then it could not go on. The AI model did not answer.',
  );
  const scene = { node_id: 'x', title: 'X' };
  const preview = {
    part: null,
    ready: [scene],
    with_my_lines: [scene, scene],
    nothing_to_go_on: [],
    locked: [],
    written: 0,
  };
  expect(fillAction(preview, false)).toBe('Write 1 scene');
  expect(fillAction(preview, true)).toBe('Write 3 scenes');
});
