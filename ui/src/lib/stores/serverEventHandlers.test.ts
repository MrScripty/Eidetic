import { refreshAiStatus } from './aiStatus.svelte.js';
import { refreshStoryQuestions } from './toCheck.svelte.js';
import { refreshDecisions, scenePlanned, sceneWritten } from './sceneDecisions.svelte.js';
import { setGenerationProblem } from './editor.svelte.js';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { setupServerEventHandlers } from './serverEventHandlers.js';
import type { ServerMessage } from '$lib/serverEventTypes.js';
import {
  invalidateScriptContext,
  refreshScriptDocumentProjection,
} from './scriptDocumentProjection.svelte.js';
import { refreshTimelineRenderProjection } from './timelineRenderProjection.svelte.js';
import { refreshBibleRenderGraphProjection } from './bibleRenderGraphProjection.svelte.js';
import { refreshChangeReviewProjection } from './changeReviewProjection.svelte.js';
import { refreshOwnedBibleGraphNodeProjections } from './bibleGraphNodeProjection.svelte.js';
import { clearProjectionRefreshQueue } from './projectionRefreshQueue.js';
import { completeGeneration, editorState } from './editor.svelte.js';
import { applyGraphRendererCommand } from './graphRendererCommands.js';
import { timelineState } from './timeline.svelte.js';
import { refreshCurrentContextStackProjection } from './contextStackProjection.svelte.js';

vi.mock('./contextStackProjection.svelte.js', () => ({
  refreshCurrentContextStackProjection: vi.fn().mockResolvedValue(undefined),
}));

vi.mock('./timelineRenderProjection.svelte.js', () => ({
  refreshTimelineRenderProjection: vi.fn(),
}));

vi.mock('./scriptDocumentProjection.svelte.js', () => ({
  invalidateScriptContext: vi.fn(),
  MAIN_SCRIPT_DOCUMENT_ID: 'script.document.main',
  refreshScriptDocumentProjection: vi.fn(),
}));

vi.mock('./storyArcProjection.svelte.js', () => ({
  refreshStoryArcListProjection: vi.fn(),
}));

vi.mock('./bibleGraphNodeProjection.svelte.js', () => ({
  refreshBibleGraphNodeListProjection: vi.fn(),
  refreshOwnedBibleGraphNodeProjections: vi.fn(),
}));

vi.mock('./bibleRenderGraphProjection.svelte.js', () => ({
  getActiveBibleRenderGraphProjectionRequest: vi.fn(() => ({
    selected_timeline_node_id: 'node.scene.beach',
    selected_node_id: 'node.character.ada',
    neighborhood_depth: 1,
    max_nodes: 200,
    max_edges: 500,
  })),
  refreshBibleRenderGraphProjection: vi.fn(),
}));

vi.mock('./semanticProposalProjection.svelte.js', () => ({
  refreshBibleReferenceProposalListProjection: vi.fn(),
}));

vi.mock('./propagationProposalProjection.svelte.js', () => ({
  refreshPropagationProposalListProjection: vi.fn(),
}));

vi.mock('./changeReviewProjection.svelte.js', () => ({
  refreshChangeReviewProjection: vi.fn(),
}));

vi.mock('./editor.svelte.js', () => ({
  appendStreamingToken: vi.fn(),
  completeGeneration: vi.fn(),
  editorState: { selectedNodeId: null },
  getEditorSessionGeneration: vi.fn(() => 0),
  setGenerationContext: vi.fn(),
  setGenerationProblem: vi.fn(),
}));

vi.mock('./toCheck.svelte.js', () => ({ refreshStoryQuestions: vi.fn() }));
vi.mock('./sceneDecisions.svelte.js', () => ({
  refreshDecisions: vi.fn(),
  scenePlanned: vi.fn(),
  sceneWritten: vi.fn(),
}));
vi.mock('./aiStatus.svelte.js', () => ({
  aiStatusState: { status: { connected: false } },
  refreshAiStatus: vi.fn(),
}));
vi.mock('./fillRun.svelte.js', () => ({ applyFillRun: vi.fn() }));

vi.mock('./graphRendererCommands.js', () => ({
  applyGraphRendererCommand: vi.fn(),
}));

const refreshTimelineRenderProjectionMock = vi.mocked(refreshTimelineRenderProjection);
const refreshScriptDocumentProjectionMock = vi.mocked(refreshScriptDocumentProjection);
const refreshBibleRenderGraphProjectionMock = vi.mocked(refreshBibleRenderGraphProjection);
const completeGenerationMock = vi.mocked(completeGeneration);
const applyGraphRendererCommandMock = vi.mocked(applyGraphRendererCommand);

class MockServerEventClient {
  connect = vi.fn();
  disconnect = vi.fn();
  readonly handlers = new Map<ServerMessage['type'], (data: ServerMessage) => void>();

  on<T extends ServerMessage['type']>(
    type: T,
    handler: (data: Extract<ServerMessage, { type: T }>) => void,
  ): () => void {
    this.handlers.set(type, handler as (data: ServerMessage) => void);
    return () => this.handlers.delete(type);
  }

  emit(message: ServerMessage): void {
    this.handlers.get(message.type)?.(message);
  }
}

beforeEach(() => {
  vi.mocked(refreshCurrentContextStackProjection).mockReset().mockResolvedValue(undefined);
  clearProjectionRefreshQueue();
  vi.mocked(invalidateScriptContext).mockClear();
  vi.mocked(refreshChangeReviewProjection).mockClear();
  refreshTimelineRenderProjectionMock.mockReset();
  refreshTimelineRenderProjectionMock.mockResolvedValue({
    version: 1,
    payload: { total_duration_ms: 1, tracks: [], clips: [], relationships: [] },
  });
  refreshScriptDocumentProjectionMock.mockReset();
  refreshScriptDocumentProjectionMock.mockResolvedValue({
    version: 1,
    payload: {
      document: { id: 'script.document.main', title: 'Script', sort_order: 0 },
      segments: [],
    },
  });
  refreshBibleRenderGraphProjectionMock.mockReset();
  refreshBibleRenderGraphProjectionMock.mockResolvedValue({
    version: 1,
    payload: { nodes: [], edges: [], neighborhoods: [], influences: [] },
  });
  completeGenerationMock.mockReset();
  applyGraphRendererCommandMock.mockReset();
  editorState.selectedNodeId = null;
  timelineState.playheadMs = 0;
});

describe('backend event projection handlers', () => {
  it('refreshes timeline projections for timeline events', async () => {
    const events = new MockServerEventClient();
    setupServerEventHandlers(events as never);

    events.emit({ type: 'timeline_changed' });

    await vi.waitFor(() => {
      expect(refreshTimelineRenderProjectionMock).toHaveBeenCalledTimes(1);
    });
  });

  it('coalesces bursty timeline projection events', async () => {
    const events = new MockServerEventClient();
    setupServerEventHandlers(events as never);

    events.emit({ type: 'timeline_changed' });
    events.emit({ type: 'hierarchy_changed' });

    await vi.waitFor(() => {
      expect(refreshTimelineRenderProjectionMock).toHaveBeenCalledTimes(1);
    });
  });

  it('refreshes affected projections for node updates without local durable patches', async () => {
    const events = new MockServerEventClient();
    setupServerEventHandlers(events as never);

    events.emit({ type: 'node_updated', node_id: 'node.beat.one' });

    await vi.waitFor(() => {
      expect(refreshTimelineRenderProjectionMock).toHaveBeenCalledTimes(1);
      expect(refreshScriptDocumentProjectionMock).toHaveBeenCalledWith({
        document_id: 'script.document.main',
      });
    });
  });

  it('refreshes projections before completing generation progress', async () => {
    const events = new MockServerEventClient();
    setupServerEventHandlers(events as never);

    events.emit({ type: 'generation_complete', node_id: 'node.beat.one' });

    await vi.waitFor(() => {
      expect(refreshTimelineRenderProjectionMock).toHaveBeenCalledTimes(1);
      expect(refreshScriptDocumentProjectionMock).toHaveBeenCalledWith({
        document_id: 'script.document.main',
      });
      expect(completeGenerationMock).toHaveBeenCalledWith('node.beat.one');
    });
  });

  it('refreshes selected context graph projections for context influence changes', async () => {
    const events = new MockServerEventClient();
    setupServerEventHandlers(events as never);

    events.emit({
      type: 'context_influence_changed',
      target_node_id: 'node.scene.beach',
    });

    await vi.waitFor(() => {
      expect(invalidateScriptContext).toHaveBeenCalledTimes(1);
      expect(refreshScriptDocumentProjectionMock).toHaveBeenCalledWith({
        document_id: 'script.document.main',
      });
      expect(refreshChangeReviewProjection).toHaveBeenCalledTimes(1);
      expect(refreshBibleRenderGraphProjectionMock).toHaveBeenCalledWith({
        selected_timeline_node_id: 'node.scene.beach',
        selected_node_id: 'node.character.ada',
        neighborhood_depth: 1,
        max_nodes: 200,
        max_edges: 500,
      });
    });
  });

  it('unsubscribes handlers during backend event teardown', async () => {
    const events = new MockServerEventClient();
    const teardown = setupServerEventHandlers(events as never);

    teardown();
    events.emit({ type: 'timeline_changed' });

    await Promise.resolve();

    expect(refreshTimelineRenderProjectionMock).not.toHaveBeenCalled();
  });

  it('clears queued projection refreshes during backend event teardown', async () => {
    const events = new MockServerEventClient();
    const teardown = setupServerEventHandlers(events as never);

    events.emit({ type: 'timeline_changed' });
    teardown();

    await Promise.resolve();

    expect(refreshTimelineRenderProjectionMock).not.toHaveBeenCalled();
  });

  it('applies graph renderer command events without polling from Svelte', () => {
    const events = new MockServerEventClient();
    setupServerEventHandlers(events as never);
    const command = { type: 'select_node', node_id: 'node.character.ada' } as const;

    events.emit(command);

    expect(applyGraphRendererCommandMock).toHaveBeenCalledWith(command);
  });

  it('applies graph renderer focus and navigation command events', () => {
    const events = new MockServerEventClient();
    setupServerEventHandlers(events as never);
    const focusCommand = { type: 'focus_node', node_id: 'node.location.beach' } as const;
    const navigationCommand = { type: 'navigate_to_node', node_id: 'node.character.ada' } as const;

    events.emit(focusCommand);
    events.emit(navigationCommand);

    expect(applyGraphRendererCommandMock).toHaveBeenCalledWith(focusCommand);
    expect(applyGraphRendererCommandMock).toHaveBeenCalledWith(navigationCommand);
  });

  it('applies backend timeline selection projection as transient editor focus', async () => {
    const events = new MockServerEventClient();
    setupServerEventHandlers(events as never);

    events.emit({ type: 'timeline_selection_changed', node_id: 'node.scene.beach' });

    expect(editorState.selectedNodeId).toBe('node.scene.beach');
    await vi.waitFor(() => {
      expect(refreshTimelineRenderProjectionMock).toHaveBeenCalledTimes(1);
      expect(refreshBibleRenderGraphProjectionMock).toHaveBeenCalledWith({
        selected_timeline_node_id: 'node.scene.beach',
        selected_node_id: 'node.character.ada',
        neighborhood_depth: 1,
        max_nodes: 200,
        max_edges: 500,
      });
    });
  });

  it('applies backend timeline playhead projection as transient timeline focus', async () => {
    const events = new MockServerEventClient();
    setupServerEventHandlers(events as never);

    events.emit({ type: 'timeline_playhead_changed', position_ms: 42_500 });

    expect(timelineState.playheadMs).toBe(42_500);
    await vi.waitFor(() => {
      expect(refreshBibleRenderGraphProjectionMock).toHaveBeenCalledWith({
        selected_timeline_node_id: 'node.scene.beach',
        selected_node_id: 'node.character.ada',
        neighborhood_depth: 1,
        max_nodes: 200,
        max_edges: 500,
      });
    });
  });
});

it('refreshes affected screenplay and invalidates prompt context after a Bible fact edit', async () => {
  vi.mocked(invalidateScriptContext).mockClear();
  const events = new MockServerEventClient();
  setupServerEventHandlers(events as never);
  events.emit({ type: 'bible_changed' });
  await vi.waitFor(() => {
    expect(refreshScriptDocumentProjectionMock).toHaveBeenCalledWith({
      document_id: 'script.document.main',
    });
  });
  expect(invalidateScriptContext).toHaveBeenCalledTimes(1);
});

it('invalidates cached prompt context when canonical screenplay changes', async () => {
  const events = new MockServerEventClient();
  const dispose = setupServerEventHandlers(events);
  events.emit({ type: 'script_changed' });
  expect(invalidateScriptContext).toHaveBeenCalled();
  await vi.waitFor(() => expect(refreshCurrentContextStackProjection).toHaveBeenCalledTimes(1));
  dispose();
});

it('coalesces screenplay and context assignment refreshes into the existing context stack owner', async () => {
  const events = new MockServerEventClient();
  const dispose = setupServerEventHandlers(events);
  events.emit({ type: 'script_changed' });
  events.emit({ type: 'context_influence_changed', target_node_id: 'node.scene.beach' });
  await vi.waitFor(() => expect(refreshCurrentContextStackProjection).toHaveBeenCalledTimes(1));
  dispose();
});

it('coalesces Bible changes into the existing owned detail refresh without clearing editor forms', async () => {
  vi.mocked(refreshOwnedBibleGraphNodeProjections).mockClear();
  const events = new MockServerEventClient();
  const dispose = setupServerEventHandlers(events);
  events.emit({ type: 'bible_changed' });
  events.emit({ type: 'bible_changed' });
  await vi.waitFor(() => expect(refreshOwnedBibleGraphNodeProjections).toHaveBeenCalledTimes(1));
  dispose();
});

it.each([
  { type: 'bible_changed' },
  { type: 'script_changed' },
  { type: 'timeline_changed' },
  { type: 'node_updated', node_id: 'scene' },
] as const)('reads the open questions and decisions again after $type', async (event) => {
  vi.mocked(refreshStoryQuestions).mockClear();
  vi.mocked(refreshDecisions).mockClear();
  const events = new MockServerEventClient();
  const dispose = setupServerEventHandlers(events as never);
  events.emit(event);
  await vi.waitFor(() => {
    expect(refreshStoryQuestions).toHaveBeenCalledOnce();
    expect(refreshDecisions).toHaveBeenCalledOnce();
  });
  dispose();
});

it('says what a scene decided once it is written, and why one was not', async () => {
  const events = new MockServerEventClient();
  const dispose = setupServerEventHandlers(events as never);
  events.emit({
    type: 'generation_planned',
    node_id: 'scene',
    settles: [],
    questions: ['Mara is dead'],
    problem: null,
  });
  expect(scenePlanned).toHaveBeenCalledWith('scene', ['Mara is dead'], null);
  vi.mocked(refreshAiStatus).mockClear();
  events.emit({ type: 'generation_complete', node_id: 'scene' });
  await vi.waitFor(() => expect(sceneWritten).toHaveBeenCalledWith('scene'));
  events.emit({ type: 'generation_error', node_id: 'b', error: 'Locked.', reason: 'locked' });
  expect(setGenerationProblem).toHaveBeenCalledWith('b', { kind: 'locked', message: 'Locked.' });
  // A scene written while the status said offline, and then a model that is gone.
  expect(refreshAiStatus).toHaveBeenCalledTimes(1);
  events.emit({ type: 'generation_error', node_id: 'b', error: 'x', reason: 'model_unavailable' });
  expect(refreshAiStatus).toHaveBeenCalledTimes(2);
  dispose();
});
