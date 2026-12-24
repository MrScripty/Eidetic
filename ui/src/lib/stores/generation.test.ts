import { beforeEach, expect, it, vi } from 'vitest';
import { generateContent } from '$lib/api.js';
import { savePages } from '$lib/pages/pageSession.svelte.js';
import {
  appendStreamingToken,
  editorState,
  resetEditorState,
  setGenerationContext,
  startGeneration,
} from './editor.svelte.js';
import { generateScene } from './generation.js';

vi.mock('$lib/api.js', () => ({ generateContent: vi.fn() }));
vi.mock('$lib/pages/pageSession.svelte.js', () => ({ savePages: vi.fn() }));

beforeEach(() => {
  vi.clearAllMocks();
  resetEditorState();
  vi.mocked(savePages).mockResolvedValue(true);
});

it('saves the page first, and does not ask the AI while words are unsaved', async () => {
  vi.mocked(savePages).mockResolvedValueOnce(false);
  await generateScene('scene');
  expect(generateContent).not.toHaveBeenCalled();
  expect(editorState.streamingNodeId).toBeNull();
  expect(editorState.generationError).toContain('not saved yet');
  await generateScene('scene');
  expect(generateContent).toHaveBeenCalledExactlyOnceWith('scene');
  expect(editorState.generationError).toBeNull();
});

it('shows why a generation was refused and can start again', async () => {
  vi.mocked(generateContent).mockRejectedValueOnce(new Error('The AI changed your line.'));
  await generateScene('scene');
  expect(editorState).toMatchObject({
    generationError: 'The AI changed your line.',
    streamingNodeId: null,
  });
});

it('starts the streamed text over when the backend tries again', () => {
  startGeneration('scene');
  setGenerationContext('scene', 'system', 'user');
  appendStreamingToken('scene', 'First try', 1);
  setGenerationContext('scene', 'system', 'user, corrected');
  expect(editorState.streamingText).toBe('');
  appendStreamingToken('scene', 'Second try', 1);
  expect(editorState.streamingText).toBe('Second try');
});
