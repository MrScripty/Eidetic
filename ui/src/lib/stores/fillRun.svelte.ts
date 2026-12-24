import { closeJustWritten } from './sceneDecisions.svelte.js';
import { getFillStatus, startFill, stopFill } from '$lib/api.js';
import type { FillItem, FillRequest, FillRun } from '$lib/fillTypes.js';
import { problemOf, type GenerationProblem } from '$lib/generationProblem.js';
import { savePages } from '$lib/pages/pageSession.svelte.js';
import {
  editorState,
  getEditorSessionGeneration,
  isWriting,
  startGeneration,
} from './editor.svelte.js';

export const fillState = $state<{
  run: FillRun | null;
  /** The strip under the page shows a run until the writer closes it. */
  shown: boolean;
  /** The dialog, and the part of the story it is about. */
  dialog: { within: string | null } | null;
  stopping: boolean;
}>({ run: null, shown: false, dialog: null, stopping: false });

export function openFill(within: string | null): void {
  fillState.dialog = { within };
}

export function closeFill(): void {
  fillState.dialog = null;
}

export function dismissFill(): void {
  fillState.shown = false;
}

/** Take the run as the backend has it now. */
export function applyFillRun(run: FillRun): void {
  const running = run.state === 'running';
  if (running && !editorState.filling) closeJustWritten();
  fillState.run = run;
  fillState.shown = running || fillState.shown;
  editorState.filling = running;
  if (!running) fillState.stopping = false;
  // The page protects the scene being written from the moment it starts.
  const writing = run.items.find((item) => item.state === 'writing')?.scene.node_id;
  if (running && writing && editorState.streamingNodeId !== writing) startGeneration(writing);
}

/** Start writing. Unsaved words are saved first, because the AI reads the saved script. */
export async function beginFill(request: FillRequest): Promise<GenerationProblem | null> {
  if (isWriting()) return { kind: 'busy', message: 'The AI is already writing.' };
  const session = getEditorSessionGeneration();
  try {
    if (!(await savePages())) {
      return {
        kind: 'failed',
        message: 'Your latest changes are not saved yet. Save them, then start again.',
      };
    }
    if (session !== getEditorSessionGeneration()) return null;
    const run = await startFill(request);
    // Events may already have brought a later state of the same run.
    if (session === getEditorSessionGeneration() && fillState.run?.id !== run.id) {
      applyFillRun(run);
    }
    return null;
  } catch (error) {
    return problemOf(error);
  }
}

export async function endFill(): Promise<void> {
  if (fillState.stopping) return;
  fillState.stopping = true;
  try {
    const run = await stopFill();
    if (run && run.id === fillState.run?.id) applyFillRun(run);
  } finally {
    fillState.stopping = false;
  }
}

/** Pick up a run that was going before the window was loaded. */
export async function refreshFill(): Promise<void> {
  const session = getEditorSessionGeneration();
  const run = await getFillStatus();
  if (run && session === getEditorSessionGeneration()) applyFillRun(run);
}

export function clearFill(): void {
  Object.assign(fillState, { run: null, shown: false, dialog: null, stopping: false });
}

export interface FillCounts {
  written: number;
  /** Scenes the run set out to write. */
  total: number;
  notWritten: FillItem[];
}

export function fillCounts(run: FillRun): FillCounts {
  return {
    written: run.items.filter((item) => item.state === 'written').length,
    total: run.items.filter((item) => item.state !== 'skipped').length,
    notWritten: run.items.filter((item) => item.state === 'skipped' || item.state === 'failed'),
  };
}
