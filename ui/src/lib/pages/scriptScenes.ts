import type { ScriptDocumentProjection } from '$lib/scriptTypes.js';
import type { TimelineRenderClip } from '$lib/timelineRenderTypes.js';
import type { StoryLevel } from '$lib/timelineTypes.js';

export interface ScriptSceneClip {
  nodeId: string;
  name: string;
  level: StoryLevel;
}

/**
 * The clips that hold screenplay text, in playing order: the lowest clip of
 * each scene, and any other clip that already has text.
 */
export function scriptScenes(
  clips: TimelineRenderClip[],
  script: ScriptDocumentProjection,
): ScriptSceneClip[] {
  const holds = (clip: TimelineRenderClip) => clip.level === 'Scene' || clip.level === 'Beat';
  const divided = new Set(clips.filter(holds).map((clip) => clip.parent_id));
  const written = new Set(
    script.segments
      .filter((segment) => segment.blocks.length > 0)
      .map((segment) => segment.segment.source_node_id),
  );
  return clips
    .filter((clip) => written.has(clip.node_id) || (holds(clip) && !divided.has(clip.node_id)))
    .sort(
      (left, right) => left.start_ms - right.start_ms || (left.node_id < right.node_id ? -1 : 1),
    )
    .map((clip) => ({ nodeId: clip.node_id, name: clip.name, level: clip.level }));
}

/**
 * Which scenes to show, given the clips on the timeline and the scenes already
 * on screen. A scene without a clip stays in its place in two cases: its clip
 * has not reached the timeline yet, or its clip was deleted while it still had
 * unsaved text. The writer decides what happens to the second kind.
 */
export function sceneOrder(
  clips: string[],
  onScreen: string[],
  hasArrived: (nodeId: string) => boolean,
  isDirty: (nodeId: string) => boolean,
): { order: string[]; removed: string[]; gone: string[] } {
  const known = new Set(clips);
  const order = [...clips];
  const removed: string[] = [];
  const gone: string[] = [];
  let previous: string | null = null;
  for (const nodeId of onScreen) {
    if (!known.has(nodeId)) {
      if (hasArrived(nodeId) && !isDirty(nodeId)) {
        gone.push(nodeId);
        continue;
      }
      order.splice(previous === null ? 0 : order.indexOf(previous) + 1, 0, nodeId);
      if (hasArrived(nodeId)) removed.push(nodeId);
    }
    previous = nodeId;
  }
  return { order, removed, gone };
}

/** Whose words are on the page, in the terms every scene list and panel uses. */
export function sceneAuthor(scene: {
  written: boolean;
  hasAiText: boolean;
  hasWriterText: boolean;
}): string {
  if (!scene.written) return 'Not written';
  if (scene.hasAiText && scene.hasWriterText) return 'You and AI';
  return scene.hasAiText ? 'AI' : 'You';
}
