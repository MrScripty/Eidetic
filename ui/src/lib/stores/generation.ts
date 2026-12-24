import { generateContent } from '$lib/api.js';
import { problemOf } from '$lib/generationProblem.js';
import { savePages } from '$lib/pages/pageSession.svelte.js';
import {
  getEditorSessionGeneration,
  isWriting,
  setGenerationProblem,
  startGeneration,
} from './editor.svelte.js';
import { closeJustWritten } from './sceneDecisions.svelte.js';

/**
 * Ask the AI to write one scene. The writer's lines are saved first, because
 * the model is given what is saved, and a refusal saves nothing.
 */
export async function generateScene(nodeId: string): Promise<void> {
  if (isWriting()) return;
  const session = getEditorSessionGeneration();
  startGeneration(nodeId);
  closeJustWritten();
  try {
    if (!(await savePages())) {
      throw new Error('Your latest changes are not saved yet. Save them, then generate again.');
    }
    if (session !== getEditorSessionGeneration()) return;
    await generateContent(nodeId);
  } catch (error) {
    if (session !== getEditorSessionGeneration()) return;
    setGenerationProblem(nodeId, problemOf(error));
  }
}
