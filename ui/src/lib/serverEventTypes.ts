import type { FillRun } from './fillTypes.js';
import type { GenerationProblemKind } from './generationProblem.js';
import type { GraphRendererCommand } from './graphRendererTypes.js';

export type ServerMessage =
  | { type: 'timeline_changed' }
  | { type: 'hierarchy_changed' }
  | { type: 'story_changed' }
  | { type: 'node_updated'; node_id: string }
  | { type: 'generation_context'; node_id: string; system_prompt: string; user_prompt: string }
  | { type: 'generation_progress'; node_id: string; token: string; tokens_generated: number }
  | { type: 'generation_complete'; node_id: string }
  | {
      type: 'generation_planned';
      node_id: string;
      settles: string[];
      questions: string[];
      problem: string | null;
    }
  | {
      type: 'generation_error';
      node_id: string;
      error: string;
      reason: GenerationProblemKind;
    }
  | { type: 'fill_changed'; run: FillRun }
  | { type: 'bible_changed' }
  | { type: 'semantic_proposals_changed' }
  | { type: 'context_influence_changed'; target_node_id: string }
  | { type: 'script_changed' }
  | { type: 'timeline_selection_changed'; node_id: string | null }
  | { type: 'timeline_playhead_changed'; position_ms: number }
  | GraphRendererCommand;
