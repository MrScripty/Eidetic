/** Test-only sample questions. */
import type { StoryQuestion, StoryStatement } from './storyReviewTypes.js';
import type { ScriptSegmentProjection } from './scriptTypes.js';

export function statement(changes: Partial<StoryStatement> = {}): StoryStatement {
  return {
    fact: 1,
    event_id: 'event.1',
    says: 'Mara Voss is alive',
    origin: { type: 'writer' },
    scene: null,
    edit: {
      kind: 'life',
      about: 'Mara Voss',
      value: 'alive',
      choices: ['alive', 'dead'],
      only_choices: true,
    },
    ...changes,
  };
}

export function question(changes: Partial<StoryQuestion> = {}): StoryQuestion {
  const wants = statement({
    fact: 2,
    event_id: 'event.2',
    says: 'Mara Voss is dead',
    origin: { type: 'ai' },
    scene: { node_id: 'harbour', title: 'Harbour' },
  });
  wants.edit = { ...wants.edit, value: 'dead' };
  return {
    wants,
    established: statement(),
    still_established: true,
    scenes: [
      { scene: { node_id: 'kitchen', title: 'Kitchen' }, reason: { type: 'written_from_it' } },
      {
        scene: { node_id: 'pier', title: 'Pier' },
        reason: { type: 'mentions', name: 'Mara Voss' },
      },
    ],
    ...changes,
  };
}

export function changedSegment(nodeId = 'kitchen', needsReview = true): ScriptSegmentProjection {
  return {
    segment: {
      id: `segment.${nodeId}`,
      document_id: 'script.document.main',
      source_node_id: nodeId,
      start_ms: 0,
      end_ms: 1,
      status: 'current',
      sort_order: 0,
    },
    blocks: [
      {
        block: {
          id: `block.${nodeId}`,
          segment_id: `segment.${nodeId}`,
          block_kind: 'action',
          text: 'Mara turns the key.',
          sort_order: 0,
        },
        revision_event_id: 'block.event',
        spans: [],
        locks: [],
      },
    ],
    impact: {
      generation_event_id: 'generation.1',
      lineage_available: true,
      needs_review: needsReview,
      causes: [],
      story: [{ was: 'Mara Voss holds Brass Key', now: 'Jonas Lind holds Brass Key' }],
      review_keys: ['story:1:2'],
    },
  };
}
