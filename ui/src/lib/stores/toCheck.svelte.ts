import { pageActions, pages } from '$lib/pages/pageSession.svelte.js';
import {
  answerStoryQuestion,
  changeStoryFact,
  getStoryQuestions,
  keepWrittenScene,
  retireStoryFact,
} from '$lib/storyReviewApi.js';
import type { StoryQuestion, StorySceneRef, StoryStatement } from '$lib/storyReviewTypes.js';
import type {
  ScriptImpactCause,
  ScriptImpactProjection,
  ScriptSegmentProjection,
} from '$lib/scriptTypes.js';
import { getEditorSessionGeneration } from './editor.svelte.js';
import {
  MAIN_SCRIPT_DOCUMENT_ID,
  getCachedScriptDocumentProjection,
} from './scriptDocumentProjection.svelte.js';
import { getCachedTimelineRenderProjection } from './timelineRenderProjection.svelte.js';
import { setWorkspaceMode, workspaceModeState } from './workspaceMode.svelte.js';
import { tick } from 'svelte';

/** What the writer is asked to decide, as the backend last gave it. */
export const toCheckState = $state<{
  questions: StoryQuestion[];
  loaded: boolean;
  error: string | null;
  /** What the last answer did, or why it was not taken. */
  message: string | null;
}>({ questions: [], loaded: false, error: null, message: null });

/** `stale` means it changed on the way, and the current version is loaded. */
export type Outcome = { ok: true } | { ok: false; stale: boolean; message: string };

export const STALE_MESSAGE =
  'This changed while you were looking at it, so nothing was done. Here is how it stands now.';

let latestRefresh = 0;

export async function refreshStoryQuestions(): Promise<void> {
  const refresh = ++latestRefresh;
  try {
    const { questions } = await getStoryQuestions();
    if (refresh !== latestRefresh) return;
    toCheckState.questions = questions;
    toCheckState.error = null;
    toCheckState.loaded = true;
  } catch (error) {
    if (refresh !== latestRefresh) return;
    toCheckState.error = messageOf(error);
  }
}

export function clearToCheck(): void {
  latestRefresh += 1;
  toCheckState.questions = [];
  toCheckState.loaded = false;
  toCheckState.error = null;
  toCheckState.message = null;
}

export function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : 'Something went wrong. Try again.';
}

function isStale(error: unknown): boolean {
  const cause = error instanceof Error ? (error.cause as { kind?: unknown } | undefined) : null;
  return cause?.kind === 'conflict';
}

/** Run one decision. Whatever comes of it, show the story as it is afterwards. */
async function decide(work: () => Promise<void>, done: string): Promise<Outcome> {
  const session = getEditorSessionGeneration();
  toCheckState.message = null;
  let outcome: Outcome = { ok: true };
  try {
    await work();
  } catch (error) {
    const stale = isStale(error);
    outcome = { ok: false, stale, message: stale ? STALE_MESSAGE : messageOf(error) };
  }
  if (session !== getEditorSessionGeneration()) return outcome;
  await refreshStoryQuestions();
  if (session !== getEditorSessionGeneration()) return outcome;
  if (outcome.ok) toCheckState.message = done;
  else if (outcome.stale) toCheckState.message = outcome.message;
  return outcome;
}

export function answerQuestion(question: StoryQuestion, accept: boolean): Promise<Outcome> {
  const { wants, established, still_established: stands } = question;
  const kept = established && stands ? established.says : null;
  return decide(
    () =>
      answerStoryQuestion({
        fact: wants.fact,
        expected_event_id: wants.event_id,
        accept,
        ...(established ? { expected_against_event_id: established.event_id } : {}),
      }),
    accept
      ? `The story now has: ${wants.says}.`
      : kept
        ? `Kept: ${kept}.`
        : `Left out: ${wants.says}.`,
  );
}

export function changeStatement(statement: StoryStatement, value: string): Promise<Outcome> {
  return decide(
    () => changeStoryFact({ fact: statement.fact, expected_event_id: statement.event_id, value }),
    `Changed to “${value.trim()}”.`,
  );
}

export function removeStatement(statement: StoryStatement): Promise<Outcome> {
  return decide(
    () => retireStoryFact({ fact: statement.fact, expected_event_id: statement.event_id }),
    `Removed: ${statement.says}.`,
  );
}

export function keepScene(segment: ScriptSegmentProjection): Promise<Outcome> {
  const { impact } = segment;
  if (!impact) return Promise.resolve({ ok: true });
  return decide(
    () =>
      keepWrittenScene({
        segment_id: segment.segment.id,
        generation_event_id: impact.generation_event_id,
        seen: impact.review_keys ?? [],
      }),
    'Marked as still fitting.',
  );
}

export type ChangedScene = ScriptSegmentProjection & { impact: ScriptImpactProjection };

/** Scenes the AI wrote from something that has changed since, in page order. */
export function changedScenes(): ChangedScene[] {
  const segments = getCachedScriptDocumentProjection({ document_id: MAIN_SCRIPT_DOCUMENT_ID })
    ?.payload.segments;
  const at = ({ segment }: ScriptSegmentProjection) =>
    pages.scenes.findIndex((scene) => scene.nodeId === segment.source_node_id);
  return (segments ?? [])
    .filter(
      (segment): segment is ChangedScene =>
        segment.impact?.needs_review === true && segment.blocks.length > 0,
    )
    .sort((left, right) => at(left) - at(right));
}

/** The heading of the scene a piece of screenplay belongs to, while it exists. */
export function sceneOfInput({ input, reason }: ScriptImpactCause): string | undefined {
  if (reason === 'deleted') return undefined;
  const segments = getCachedScriptDocumentProjection({ document_id: MAIN_SCRIPT_DOCUMENT_ID })
    ?.payload.segments;
  const found = segments?.find(({ segment, blocks }) =>
    input.kind === 'script_segment'
      ? segment.id === input.segment_id
      : input.kind === 'script_block' && blocks.some(({ block }) => block.id === input.block_id),
  );
  return pages.scenes.find((scene) => scene.nodeId === found?.segment.source_node_id)?.title;
}

export function toCheckCount(): number {
  return toCheckState.questions.length + changedScenes().length;
}

/** The scene or beat on the page that a scene stands for. */
export function pageSceneOf(nodeId: string): string | null {
  if (pages.scenes.some((scene) => scene.nodeId === nodeId)) return nodeId;
  const clips = getCachedTimelineRenderProjection()?.payload.clips ?? [];
  const isBeat = (id: string) =>
    clips.some((clip) => clip.node_id === id && clip.parent_id === nodeId);
  return pages.scenes.find((scene) => isBeat(scene.nodeId))?.nodeId ?? null;
}

/** The scene's heading as written on the page, or its name before it has one. */
export function sceneTitle(scene: StorySceneRef): string {
  return pages.scenes.find((item) => item.nodeId === scene.node_id)?.title ?? scene.title;
}

export async function openScene(nodeId: string): Promise<void> {
  const target = pageSceneOf(nodeId);
  if (!target) return;
  if (workspaceModeState.mode === 'graph') {
    setWorkspaceMode('script');
    await tick();
  }
  pageActions.goTo(target);
}

/** What to show beside each scene in the lists, by the scene on the page. */
export function sceneMarks(): Record<string, string> {
  const marks: Record<string, string> = {};
  for (const { segment } of changedScenes()) marks[segment.source_node_id ?? ''] = 'May not fit';
  const questioned = toCheckState.questions.flatMap(({ wants, established }) => {
    const [from, against] = [wants.scene, established?.scene].map(
      (scene) => scene && pageSceneOf(scene.node_id),
    );
    return [from, against === from ? null : against].filter((nodeId) => typeof nodeId === 'string');
  });
  // A question comes first: its answer may change what still fits.
  for (const nodeId of questioned) {
    const count = questioned.filter((other) => other === nodeId).length;
    marks[nodeId] = count === 1 ? '1 question' : `${count} questions`;
  }
  return marks;
}
