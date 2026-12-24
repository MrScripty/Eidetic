import type { GenerationProblem } from '../generationProblem.js';
import type { NodeId, StoryLevel } from '../timelineTypes.js';

/**
 * Transient UI state for the node editor panel. Frontend-owned.
 */
export const editorState = $state<{
  selectedNodeId: NodeId | null;
  /** Selected hierarchy level for the editor panel. */
  selectedLevel: StoryLevel | null;
  /** Node ID currently streaming generation. */
  streamingNodeId: NodeId | null;
  /** Accumulated streaming text during generation. */
  streamingText: string;
  /** Number of tokens received so far. */
  streamingTokenCount: number;
  /** Formatted AI prompt context (system + user) for the active generation. */
  generationContext: { system: string; user: string } | null;
  /** Node ID that the generationContext belongs to. */
  lastGenerationNodeId: NodeId | null;
  /** Why the last generation did not write anything. */
  generationProblem: GenerationProblem | null;
  /** The AI is writing every missing scene, so the next one follows by itself. */
  filling: boolean;
}>({
  selectedNodeId: null,
  selectedLevel: null,
  streamingNodeId: null,
  streamingText: '',
  streamingTokenCount: 0,
  generationContext: null,
  lastGenerationNodeId: null,
  generationProblem: null,
  filling: false,
});

let editorSessionGeneration = 0;

/** Captures the editor lifetime, including reopening the same project/node IDs. */
export function getEditorSessionGeneration(): number {
  return editorSessionGeneration;
}

export function resetEditorState(): void {
  editorSessionGeneration += 1;
  editorState.selectedNodeId = null;
  editorState.selectedLevel = null;
  editorState.streamingNodeId = null;
  editorState.streamingText = '';
  editorState.streamingTokenCount = 0;
  editorState.generationContext = null;
  editorState.lastGenerationNodeId = null;
  editorState.generationProblem = null;
  editorState.filling = false;
}

/** Whether the AI is writing anything, so nothing else can start. */
export function isWriting(): boolean {
  return editorState.streamingNodeId !== null || editorState.filling;
}

/** Reset streaming state and begin a new generation for a single node. */
export function startGeneration(nodeId: string): void {
  editorState.streamingNodeId = nodeId;
  editorState.streamingText = '';
  editorState.streamingTokenCount = 0;
  editorState.generationContext = null;
  editorState.lastGenerationNodeId = nodeId;
  editorState.generationProblem = null;
}

/** Append a streaming token if it matches the active generation. */
export function appendStreamingToken(nodeId: string, token: string, count: number): void {
  if (editorState.filling && editorState.streamingNodeId !== nodeId) startGeneration(nodeId);
  if (editorState.streamingNodeId !== nodeId) return;
  editorState.streamingText += token;
  editorState.streamingTokenCount = count;
}

/** Finalize a completed generation. */
export function completeGeneration(nodeId: string): void {
  if (editorState.streamingNodeId !== nodeId) return;
  editorState.streamingNodeId = null;
  editorState.streamingText = '';
}

/** Store the AI generation context (formatted prompts). */
export function setGenerationContext(nodeId: string, system: string, user: string): void {
  if (editorState.filling && editorState.streamingNodeId !== nodeId) startGeneration(nodeId);
  if (editorState.streamingNodeId !== nodeId) return;
  // A second context is a second attempt, which starts its text again.
  editorState.streamingText = '';
  editorState.streamingTokenCount = 0;
  editorState.generationContext = { system, user };
}

/** Record why a scene was not written. */
export function setGenerationProblem(nodeId: string, problem: GenerationProblem): void {
  if (editorState.streamingNodeId !== nodeId) return;
  editorState.lastGenerationNodeId = nodeId;
  editorState.generationProblem = problem;
  editorState.streamingNodeId = null;
  editorState.streamingText = '';
}
