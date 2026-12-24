import { beforeEach, expect, it, vi } from 'vitest';
import * as api from '$lib/storyReviewApi.js';
import { changedSegment, question, statement } from '$lib/storyReview.fixture.js';
import { resetEditorState } from './editor.svelte.js';
import {
  STALE_MESSAGE,
  answerQuestion,
  changeStatement,
  changedScenes,
  clearToCheck,
  keepScene,
  openScene,
  refreshStoryQuestions,
  sceneMarks,
  sceneOfInput,
  sceneTitle,
  toCheckCount,
  toCheckState,
} from './toCheck.svelte.js';

const shown = vi.hoisted(() => ({
  segments: [] as unknown[],
  goTo: vi.fn(),
  pages: {
    scenes: [
      { nodeId: 'harbour', title: 'EXT. HARBOUR - DAY' },
      { nodeId: 'beat', title: 'INT. KITCHEN - NIGHT' },
      { nodeId: 'pier', title: 'Pier' },
    ],
  },
}));

vi.mock('$lib/storyReviewApi.js', () => ({
  answerStoryQuestion: vi.fn(),
  changeStoryFact: vi.fn(),
  getStoryQuestions: vi.fn(),
  keepWrittenScene: vi.fn(),
  retireStoryFact: vi.fn(),
}));
vi.mock('$lib/pages/pageSession.svelte.js', () => ({
  pages: shown.pages,
  pageActions: { goTo: shown.goTo },
}));
vi.mock('./scriptDocumentProjection.svelte.js', () => ({
  MAIN_SCRIPT_DOCUMENT_ID: 'script.document.main',
  getCachedScriptDocumentProjection: () => ({ payload: { segments: shown.segments } }),
}));
vi.mock('./timelineRenderProjection.svelte.js', () => ({
  getCachedTimelineRenderProjection: () => ({
    payload: { clips: [{ node_id: 'beat', parent_id: 'kitchen' }] },
  }),
}));

const conflict = () => new Error('moved on', { cause: { kind: 'conflict' } });

beforeEach(() => {
  vi.resetAllMocks();
  resetEditorState();
  clearToCheck();
  shown.segments = [];
  vi.mocked(api.getStoryQuestions).mockResolvedValue({ questions: [question()] });
});

it('counts questions and scenes that no longer fit, and marks them where they are', async () => {
  await refreshStoryQuestions();
  shown.segments = [changedSegment('pier'), changedSegment('beat'), changedSegment('x', false)];
  expect(changedScenes().map((scene) => scene.segment.source_node_id)).toEqual(['beat', 'pier']);
  expect(toCheckCount()).toBe(3);
  expect(sceneMarks()).toEqual({
    beat: 'May not fit',
    pier: 'May not fit',
    harbour: '1 question',
  });
});

it('names scenes by their heading and opens the first beat of a divided scene', async () => {
  expect(sceneTitle({ node_id: 'harbour', title: 'Harbour' })).toBe('EXT. HARBOUR - DAY');
  expect(sceneTitle({ node_id: 'kitchen', title: 'Kitchen' })).toBe('Kitchen');
  await openScene('kitchen');
  expect(shown.goTo).toHaveBeenCalledExactlyOnceWith('beat');
});

it('names the scene that a changed line or element belongs to', () => {
  shown.segments = [changedSegment('harbour')];
  const cause = {
    dependency_id: 'generation.1.input.0',
    input: { kind: 'script_block' as const, block_id: 'block.harbour' },
    consumed_revision_event_id: 'event.1',
    current_revision_event_id: 'event.2',
    reason: 'changed' as const,
    input_excerpt: null,
  };
  expect(sceneOfInput(cause)).toBe('EXT. HARBOUR - DAY');
  const segment = { kind: 'script_segment' as const, segment_id: 'segment.harbour' };
  expect(sceneOfInput({ ...cause, input: segment })).toBe('EXT. HARBOUR - DAY');
  expect(sceneOfInput({ ...cause, reason: 'deleted' })).toBeUndefined();
});

it('answers with both sides as the writer saw them', async () => {
  await refreshStoryQuestions();
  vi.mocked(api.getStoryQuestions).mockResolvedValue({ questions: [] });
  expect(await answerQuestion(question(), false)).toEqual({ ok: true });
  expect(api.answerStoryQuestion).toHaveBeenCalledWith({
    fact: 2,
    expected_event_id: 'event.2',
    accept: false,
    expected_against_event_id: 'event.1',
  });
  expect(toCheckState.questions).toEqual([]);
  expect(toCheckState.message).toBe('Kept: Mara Voss is alive.');
});

it('shows how things stand now when an answer has gone stale', async () => {
  const newer = question({ established: statement({ event_id: 'event.3', says: 'Mara left' }) });
  vi.mocked(api.getStoryQuestions).mockResolvedValue({ questions: [newer] });
  vi.mocked(api.answerStoryQuestion).mockRejectedValue(conflict());
  expect(await answerQuestion(question(), true)).toMatchObject({ ok: false, stale: true });
  expect(toCheckState.message).toBe(STALE_MESSAGE);
  expect(toCheckState.questions[0]?.established?.says).toBe('Mara left');
});

it('keeps what is wrong with a value beside the value', async () => {
  vi.mocked(api.changeStoryFact).mockRejectedValue(
    new Error('The Moon is not a character in the bible.', { cause: { kind: 'bad_request' } }),
  );
  expect(await changeStatement(statement(), 'The Moon')).toEqual({
    ok: false,
    stale: false,
    message: 'The Moon is not a character in the bible.',
  });
  expect(toCheckState.message).toBeNull();
});

it('keeps a scene for exactly the changes that were on screen', async () => {
  const scene = changedSegment();
  await keepScene(scene);
  expect(api.keepWrittenScene).toHaveBeenCalledWith({
    segment_id: 'segment.kitchen',
    generation_event_id: 'generation.1',
    seen: ['story:1:2'],
  });
});

it('keeps the last questions when a read fails, and ignores a read from the last project', async () => {
  await refreshStoryQuestions();
  vi.mocked(api.getStoryQuestions).mockRejectedValueOnce(new Error('The file is gone.'));
  await refreshStoryQuestions();
  expect(toCheckState).toMatchObject({ error: 'The file is gone.' });
  expect(toCheckState.questions).toHaveLength(1);

  let finish: (list: { questions: [] }) => void = () => {};
  vi.mocked(api.getStoryQuestions).mockReturnValueOnce(
    new Promise((resolve) => (finish = resolve)),
  );
  const late = refreshStoryQuestions();
  clearToCheck();
  finish({ questions: [] });
  await late;
  expect(toCheckState.loaded).toBe(false);
});
