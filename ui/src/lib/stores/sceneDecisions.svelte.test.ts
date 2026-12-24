import { beforeEach, expect, it, vi } from 'vitest';
import { getSceneStatements } from '$lib/storyReviewApi.js';
import { statement } from '$lib/storyReview.fixture.js';
import { editorState, resetEditorState } from './editor.svelte.js';
import {
  clearDecisions,
  refreshDecisions,
  sceneDecisions,
  scenePlanned,
  sceneWritten,
  showDecisions,
} from './sceneDecisions.svelte.js';

vi.mock('$lib/storyReviewApi.js', () => ({ getSceneStatements: vi.fn() }));
vi.mock('./toCheck.svelte.js', () => ({ messageOf: (error: Error) => error.message }));

const scene = { node_id: 'harbour', title: 'Harbour' };
const byAi = statement({ fact: 7, says: 'Mara: broken wrist', origin: { type: 'ai' } });
const answer = (...statements: ReturnType<typeof statement>[]) => ({ scene, statements });

beforeEach(() => {
  vi.resetAllMocks();
  resetEditorState();
  clearDecisions();
  vi.mocked(getSceneStatements).mockResolvedValue(answer(statement(), byAi));
});

it('says once what the AI decided, and leaves out what the writer did', async () => {
  scenePlanned('harbour', ['Mara is dead'], null);
  await sceneWritten('harbour');
  expect(sceneDecisions.justWritten).toMatchObject({
    decided: [{ fact: 7 }],
    questions: 1,
    unplanned: false,
  });
});

it('stays quiet when nothing was decided, and during a run over many scenes', async () => {
  vi.mocked(getSceneStatements).mockResolvedValue(answer(statement()));
  await sceneWritten('harbour');
  expect(sceneDecisions.justWritten).toBeNull();
  editorState.filling = true;
  scenePlanned('harbour', [], 'cut short');
  await sceneWritten('harbour');
  expect(sceneDecisions.justWritten).toBeNull();
});

it('reports a scene written without a plan even when the decisions cannot be read', async () => {
  vi.mocked(getSceneStatements).mockRejectedValue(new Error('no'));
  scenePlanned('harbour', [], 'cut short');
  await sceneWritten('harbour');
  expect(sceneDecisions.justWritten).toMatchObject({ unplanned: true, decided: [] });
});

it('never shows one scene under the name of another', async () => {
  let first: (value: ReturnType<typeof answer>) => void = () => {};
  vi.mocked(getSceneStatements).mockReturnValueOnce(new Promise((resolve) => (first = resolve)));
  const late = showDecisions('kitchen');
  await showDecisions('harbour');
  first(answer(statement({ says: 'late' })));
  await late;
  expect(sceneDecisions.nodeId).toBe('harbour');
  expect(sceneDecisions.statements).toHaveLength(2);
});

it('follows a change made anywhere', async () => {
  await sceneWritten('harbour');
  await showDecisions('harbour');
  vi.mocked(getSceneStatements).mockResolvedValue(answer());
  await refreshDecisions();
  expect(sceneDecisions.statements).toEqual([]);
  expect(sceneDecisions.justWritten?.decided).toEqual([]);
});
