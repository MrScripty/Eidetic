import { beforeEach, describe, expect, it, vi } from 'vitest';

import { reviseScene, setScriptLock, startScene } from '$lib/commandApi.js';
import { getScriptDocumentProjection } from '$lib/projectionApi.js';
import type { ScriptImpactProjection, ScriptDocumentProjection } from '$lib/scriptTypes.js';
import type { ProjectionEnvelope } from '$lib/projectionTypes.js';
import {
  applySceneRevision,
  applySceneStart,
  applyScriptLockCommand,
  clearScriptDocumentProjection,
  getCachedScriptDocumentProjection,
  getScriptDocumentProjectionError,
  isScriptDocumentProjectionPending,
  refreshScriptDocumentProjection,
  scriptDocumentProjectionState,
} from './scriptDocumentProjection.svelte.js';

vi.mock('$lib/commandApi.js', () => ({
  reviseScene: vi.fn(),
  setScriptLock: vi.fn(),
  startScene: vi.fn(),
}));

vi.mock('$lib/projectionApi.js', () => ({
  getScriptDocumentProjection: vi.fn(),
}));

const reviseSceneMock = vi.mocked(reviseScene);
const setScriptLockMock = vi.mocked(setScriptLock);
const getScriptDocumentProjectionMock = vi.mocked(getScriptDocumentProjection);

const key = {
  document_id: 'script.document/main one',
};

const revision = {
  document_id: 'script.document/main one',
  source_node_id: 'node.beat.opening',
  expected_blocks: [{ block_id: 'script.block.action-1', revision_event_id: 'event-script-1' }],
  blocks: [
    { block_id: 'script.block.action-1', block_kind: 'action' as const, text: '  Ada — 雨\n\n' },
  ],
};

const started = {
  ...revision,
  new_node_id: 'node.two',
  new_node_name: 'INT. CAFE',
  new_blocks: [{ block_kind: 'scene_heading' as const, text: 'INT. CAFE' }],
};

const projection = {
  version: 5,
  change_event_id: 'event-script-1',
  payload: {
    document: {
      id: 'script.document/main one',
      title: 'Pilot',
      sort_order: 0,
    },
    segments: [
      {
        segment: {
          id: 'script.segment.beat-1',
          document_id: 'script.document/main one',
          source_node_id: 'node.beat.opening',
          start_ms: 1000,
          end_ms: 5000,
          status: 'current' as const,
          sort_order: 1,
        },
        blocks: [
          {
            block: {
              id: 'script.block.action-1',
              segment_id: 'script.segment.beat-1',
              block_kind: 'action' as const,
              text: 'Ada enters with a wet umbrella.',
              sort_order: 2,
            },
            spans: [],
            locks: [],
          },
        ],
      },
    ],
  },
};

const newerProjection = {
  ...projection,
  version: 7,
  change_event_id: 'event-script-7',
  payload: {
    ...projection.payload,
    segments: [
      {
        segment: {
          id: 'script.segment.beat-1',
          document_id: 'script.document/main one',
          source_node_id: 'node.beat.opening',
          start_ms: 1000,
          end_ms: 5000,
          status: 'current' as const,
          sort_order: 1,
        },
        blocks: [
          {
            block: {
              id: 'script.block.action-2',
              segment_id: 'script.segment.beat-1',
              block_kind: 'action' as const,
              text: 'Ada enters through fog.',
              sort_order: 2,
            },
            spans: [],
            locks: [],
          },
        ],
      },
    ],
  },
};

const olderProjection = {
  ...projection,
  version: 6,
  change_event_id: 'event-script-6',
  payload: {
    ...projection.payload,
    segments: [
      {
        segment: {
          id: 'script.segment.beat-1',
          document_id: 'script.document/main one',
          source_node_id: 'node.beat.opening',
          start_ms: 1000,
          end_ms: 5000,
          status: 'current' as const,
          sort_order: 1,
        },
        blocks: [
          {
            block: {
              id: 'script.block.action-3',
              segment_id: 'script.segment.beat-1',
              block_kind: 'action' as const,
              text: 'Ada enters in sunlight.',
              sort_order: 2,
            },
            spans: [],
            locks: [],
          },
        ],
      },
    ],
  },
};

function resetProjectionState(): void {
  for (const cacheKey of Object.keys(scriptDocumentProjectionState.projections)) {
    delete scriptDocumentProjectionState.projections[cacheKey];
  }
  for (const cacheKey of Object.keys(scriptDocumentProjectionState.pending)) {
    delete scriptDocumentProjectionState.pending[cacheKey];
  }
  for (const cacheKey of Object.keys(scriptDocumentProjectionState.errors)) {
    delete scriptDocumentProjectionState.errors[cacheKey];
  }
}

beforeEach(() => {
  resetProjectionState();
  reviseSceneMock.mockReset();
  setScriptLockMock.mockReset();
  getScriptDocumentProjectionMock.mockReset();
});

describe('script document projection store', () => {
  it('refreshes review impact without changing authored output and refuses stale clean results', async () => {
    const impact: ScriptImpactProjection = {
      generation_event_id: 'generation-B',
      lineage_available: true,
      needs_review: true,
      causes: [
        {
          dependency_id: 'generation-B.input-A',
          input: { kind: 'script_block', block_id: 'source-A' },
          consumed_revision_event_id: 'A-before',
          current_revision_event_id: null,
          reason: 'deleted',
          input_excerpt: '  Consumed A — 雨\n\n',
        },
      ],
    };
    const reviewed = {
      ...newerProjection,
      payload: {
        ...newerProjection.payload,
        segments: newerProjection.payload.segments.map((segment) => ({ ...segment, impact })),
      },
    };
    getScriptDocumentProjectionMock.mockResolvedValueOnce(reviewed);
    await refreshScriptDocumentProjection(key);
    getScriptDocumentProjectionMock.mockResolvedValueOnce(olderProjection);
    await refreshScriptDocumentProjection(key);
    const cached = getCachedScriptDocumentProjection(key);
    expect(cached?.payload.segments[0]?.impact).toEqual(impact);
    expect(cached?.payload.segments[0]?.blocks).toEqual(
      newerProjection.payload.segments[0]?.blocks,
    );
  });
  it('stores backend projection reads and clears pending state', async () => {
    getScriptDocumentProjectionMock.mockResolvedValue(projection);

    await expect(refreshScriptDocumentProjection(key)).resolves.toEqual(projection);

    expect(getScriptDocumentProjectionMock).toHaveBeenCalledWith(key);
    expect(getCachedScriptDocumentProjection(key)).toEqual(projection);
    expect(isScriptDocumentProjectionPending(key)).toBe(false);
    expect(getScriptDocumentProjectionError(key)).toBeUndefined();
  });

  it('records read errors without caching a projection', async () => {
    getScriptDocumentProjectionMock.mockRejectedValue(new Error('script document not found'));

    await expect(refreshScriptDocumentProjection(key)).rejects.toThrow('script document not found');

    expect(getCachedScriptDocumentProjection(key)).toBeUndefined();
    expect(isScriptDocumentProjectionPending(key)).toBe(false);
    expect(getScriptDocumentProjectionError(key)).toBe('script document not found');
  });

  it('stores command response projections without reading legacy script state', async () => {
    reviseSceneMock.mockResolvedValue({
      outcome: 'recorded',
      projection,
    });

    await expect(applySceneRevision(revision, 'command-script-1')).resolves.toEqual({
      outcome: 'recorded',
      projection,
    });

    expect(reviseSceneMock).toHaveBeenCalledWith(revision, 'command-script-1');
    expect(getScriptDocumentProjectionMock).not.toHaveBeenCalled();
    expect(getCachedScriptDocumentProjection(key)).toEqual(projection);
  });

  it('records command errors and leaves cached projections unchanged', async () => {
    getScriptDocumentProjectionMock.mockResolvedValue(projection);
    await refreshScriptDocumentProjection(key);
    reviseSceneMock.mockRejectedValue(new Error('command conflict'));

    await expect(applySceneRevision(revision, 'command-script-1')).rejects.toThrow(
      'command conflict',
    );

    expect(getCachedScriptDocumentProjection(key)).toEqual(projection);
    expect(isScriptDocumentProjectionPending(key)).toBe(false);
    expect(getScriptDocumentProjectionError(key)).toBe('command conflict');
  });

  it('does not replace cached script projections with stale refresh results', async () => {
    getScriptDocumentProjectionMock.mockResolvedValueOnce(newerProjection);
    await refreshScriptDocumentProjection(key);
    getScriptDocumentProjectionMock.mockResolvedValueOnce(olderProjection);

    await expect(refreshScriptDocumentProjection(key)).resolves.toEqual(olderProjection);

    expect(getCachedScriptDocumentProjection(key)).toEqual(newerProjection);
    expect(isScriptDocumentProjectionPending(key)).toBe(false);
    expect(getScriptDocumentProjectionError(key)).toBeUndefined();
  });

  it('does not replace cached script projections with stale command responses', async () => {
    getScriptDocumentProjectionMock.mockResolvedValueOnce(newerProjection);
    await refreshScriptDocumentProjection(key);
    reviseSceneMock.mockResolvedValue({
      outcome: 'recorded',
      projection: olderProjection,
    });

    await expect(applySceneRevision(revision, 'command-script-1')).resolves.toEqual({
      outcome: 'recorded',
      projection: olderProjection,
    });

    expect(getCachedScriptDocumentProjection(key)).toEqual(newerProjection);
    expect(isScriptDocumentProjectionPending(key)).toBe(false);
    expect(getScriptDocumentProjectionError(key)).toBeUndefined();
  });

  it('stores lock command response projections by explicit document id', async () => {
    setScriptLockMock.mockResolvedValue({
      outcome: 'recorded',
      projection,
    });

    await expect(
      applyScriptLockCommand(
        {
          lock_id: 'script.lock.action-1',
          span_id: 'script.block.action-1.span.main',
          reason: 'User approved wording.',
        },
        'script.document/main one',
        'command-lock-1',
      ),
    ).resolves.toEqual({
      outcome: 'recorded',
      projection,
    });

    expect(setScriptLockMock).toHaveBeenCalledWith(
      {
        lock_id: 'script.lock.action-1',
        span_id: 'script.block.action-1.span.main',
        reason: 'User approved wording.',
      },
      'command-lock-1',
    );
    expect(getCachedScriptDocumentProjection(key)).toEqual(projection);
  });

  it('clears cached projection state for one script document', async () => {
    getScriptDocumentProjectionMock.mockResolvedValue(projection);
    await refreshScriptDocumentProjection(key);

    clearScriptDocumentProjection(key);

    expect(getCachedScriptDocumentProjection(key)).toBeUndefined();
    expect(isScriptDocumentProjectionPending(key)).toBe(false);
    expect(getScriptDocumentProjectionError(key)).toBeUndefined();
  });
});

it.each([
  {
    name: 'a scene revision',
    command: reviseScene,
    apply: () => applySceneRevision(revision, 'save-1'),
    payload: revision,
  },
  {
    name: 'a new scene',
    command: startScene,
    apply: () => applySceneStart(started, 'save-1'),
    payload: started,
  },
])('publishes $name and invalidates prompt memory only on success', async (save) => {
  clearScriptDocumentProjection(key);
  const command = vi.mocked<(...args: never[]) => Promise<unknown>>(save.command);
  const before = scriptDocumentProjectionState.contextRevision;
  command.mockRejectedValueOnce(new Error('screenplay changed'));
  await expect(save.apply()).rejects.toThrow('screenplay changed');
  expect(scriptDocumentProjectionState.contextRevision).toBe(before);
  expect(getCachedScriptDocumentProjection(key)).toBeUndefined();
  command.mockResolvedValueOnce({ outcome: 'recorded', projection });
  await save.apply();
  expect(command).toHaveBeenLastCalledWith(save.payload, 'save-1');
  expect(getCachedScriptDocumentProjection(key)).toEqual(projection);
  expect(scriptDocumentProjectionState.contextRevision).toBe(before + 1);
});

it('a pre-fact read cannot hide a newer Bible review cause with unchanged screenplay text', async () => {
  const before: ProjectionEnvelope<ScriptDocumentProjection> = structuredClone(projection);
  const after = structuredClone(before);
  after.version += 1;
  after.change_event_id = 'Bible-edit';
  after.payload.segments[0]!.impact = {
    generation_event_id: 'generation',
    output_block_id: after.payload.segments[0]!.blocks[0]!.block.id,
    lineage_available: true,
    needs_review: true,
    causes: [
      {
        dependency_id: 'consumed-fact',
        input: {
          kind: 'bible_field',
          node_id: 'Mara',
          part_key: 'profile',
          field_key: 'tagline',
          field_id: 'Mara.tagline',
        },
        consumed_revision_event_id: 'red',
        current_revision_event_id: 'blue',
        reason: 'changed',
        input_excerpt: 'Red umbrella',
      },
    ],
  };
  let resolveOld!: (value: ProjectionEnvelope<ScriptDocumentProjection>) => void;
  getScriptDocumentProjectionMock.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        resolveOld = resolve;
      }),
  );
  getScriptDocumentProjectionMock.mockResolvedValueOnce(after);
  const oldRead = refreshScriptDocumentProjection(key);
  await refreshScriptDocumentProjection(key);
  resolveOld(before);
  await oldRead;
  expect(getCachedScriptDocumentProjection(key)).toEqual(after);
  expect(getCachedScriptDocumentProjection(key)?.payload.segments[0]?.blocks).toEqual(
    before.payload.segments[0]?.blocks,
  );
});
