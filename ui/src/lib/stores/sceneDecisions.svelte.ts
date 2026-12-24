import { getSceneStatements } from '$lib/storyReviewApi.js';
import type { StoryStatement } from '$lib/storyReviewTypes.js';
import { editorState, getEditorSessionGeneration } from './editor.svelte.js';
import { messageOf } from './toCheck.svelte.js';

export interface WrittenScene {
  nodeId: string;
  /** What the AI decided here that later scenes follow. */
  decided: StoryStatement[];
  /** How many things it wanted that disagree with the story. */
  questions: number;
  /** It was written without working out first what it decides. */
  unplanned: boolean;
}

export const sceneDecisions = $state<{
  /** The scene the list below belongs to. */
  nodeId: string | null;
  statements: StoryStatement[];
  loaded: boolean;
  error: string | null;
  /** Shown once under the page, until the writer closes it. */
  justWritten: WrittenScene | null;
}>({ nodeId: null, statements: [], loaded: false, error: null, justWritten: null });

interface Plan {
  questions: number;
  problem: boolean;
}

/** The plan each scene is being written from, until it is written. */
let plans: Record<string, Plan> = {};
let latestRead = 0;

export function scenePlanned(nodeId: string, questions: string[], problem: string | null): void {
  plans[nodeId] = { questions: questions.length, problem: problem !== null };
}

/** Say once what a scene decided. A run over many scenes has its own summary. */
export async function sceneWritten(nodeId: string): Promise<void> {
  const plan = plans[nodeId];
  delete plans[nodeId];
  if (editorState.filling) return;
  const session = getEditorSessionGeneration();
  let decided: StoryStatement[] = [];
  try {
    const { statements } = await getSceneStatements(nodeId);
    decided = statements.filter((statement) => statement.origin.type === 'ai');
  } catch {
    // The list in the scene details reports a read that fails.
  }
  if (session !== getEditorSessionGeneration()) return;
  const written = {
    nodeId,
    decided,
    questions: plan?.questions ?? 0,
    unplanned: plan?.problem ?? false,
  };
  const worthSaying = decided.length > 0 || written.questions > 0 || written.unplanned;
  sceneDecisions.justWritten = worthSaying ? written : null;
}

export function closeJustWritten(): void {
  sceneDecisions.justWritten = null;
}

/** Read what one scene decided. A new scene shows nothing of the last one. */
export async function showDecisions(nodeId: string): Promise<void> {
  const read = ++latestRead;
  if (sceneDecisions.nodeId !== nodeId) {
    sceneDecisions.nodeId = nodeId;
    sceneDecisions.statements = [];
    sceneDecisions.loaded = false;
    sceneDecisions.error = null;
  }
  try {
    const { statements } = await getSceneStatements(nodeId);
    if (read !== latestRead) return;
    sceneDecisions.statements = statements;
    sceneDecisions.loaded = true;
    sceneDecisions.error = null;
  } catch (error) {
    if (read === latestRead) sceneDecisions.error = messageOf(error);
  }
}

/** Read again after the story changed. */
export async function refreshDecisions(): Promise<void> {
  const { nodeId, justWritten } = sceneDecisions;
  const session = getEditorSessionGeneration();
  if (nodeId) await showDecisions(nodeId);
  if (!justWritten || session !== getEditorSessionGeneration()) return;
  try {
    const { statements } = await getSceneStatements(justWritten.nodeId);
    if (sceneDecisions.justWritten?.nodeId !== justWritten.nodeId) return;
    sceneDecisions.justWritten.decided = statements.filter(({ origin }) => origin.type === 'ai');
  } catch {
    // It keeps what it said.
  }
}

export function clearDecisions(): void {
  latestRead += 1;
  plans = {};
  Object.assign(sceneDecisions, {
    nodeId: null,
    statements: [],
    loaded: false,
    error: null,
    justWritten: null,
  });
}
