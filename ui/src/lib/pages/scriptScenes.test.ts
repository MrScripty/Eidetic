import { expect, it } from 'vitest';
import type { ScriptDocumentProjection } from '$lib/scriptTypes.js';
import type { TimelineRenderClip } from '$lib/timelineRenderTypes.js';
import { sceneAuthor, sceneOrder, scriptScenes } from './scriptScenes.js';

const clip = (node_id: string, level: string, start_ms: number, parent_id: string | null = null) =>
  ({ node_id, name: node_id, level, start_ms, parent_id }) as TimelineRenderClip;

const script = (...written: string[]) =>
  ({
    segments: written.map((source_node_id) => ({ segment: { source_node_id }, blocks: [{}] })),
  }) as unknown as ScriptDocumentProjection;

it('shows the lowest clips in playing order, and any clip that already has text', () => {
  const clips = [
    clip('late', 'Scene', 200),
    clip('act', 'Act', 0),
    clip('beat', 'Beat', 50, 'divided'),
    clip('divided', 'Scene', 0),
  ];
  const ids = (projection: ScriptDocumentProjection) =>
    scriptScenes(clips, projection).map(({ nodeId }) => nodeId);
  expect(ids(script())).toEqual(['beat', 'late']);
  expect(ids(script('act', 'divided'))).toEqual(['act', 'divided', 'beat', 'late']);
});

it('keeps a new scene in place until its clip reaches the timeline', () => {
  const place = (clips: string[], arrived: string[], dirty: string[] = []) =>
    sceneOrder(
      clips,
      ['one', 'new', 'two'],
      (nodeId) => arrived.includes(nodeId),
      (nodeId) => dirty.includes(nodeId),
    );
  // Saved, but the timeline is a moment behind.
  expect(place(['one', 'two'], ['one', 'two'])).toEqual({
    order: ['one', 'new', 'two'],
    removed: [],
    gone: [],
  });
  const all = ['one', 'new', 'two'];
  expect(place(['one', 'two'], all)).toEqual({ order: ['one', 'two'], removed: [], gone: ['new'] });
  expect(place(['one', 'two'], all, ['new'])).toEqual({ order: all, removed: ['new'], gone: [] });
});

it('says whose words a scene holds', () => {
  const author = (written: boolean, hasWriterText: boolean, hasAiText: boolean) =>
    sceneAuthor({ written, hasWriterText, hasAiText });
  expect(author(false, false, false)).toBe('Not written');
  expect(author(true, true, false)).toBe('You');
  expect(author(true, false, true)).toBe('AI');
  expect(author(true, true, true)).toBe('You and AI');
});
