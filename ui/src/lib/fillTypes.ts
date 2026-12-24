import type { GenerationProblem } from './generationProblem.js';
import type { StorySceneRef } from './storyReviewTypes.js';

/** Mirrors `crates/server/src/fill_gaps.rs`. */
export interface FillPreview {
  /** The part's own name. Null for the whole story. */
  part: string | null;
  ready: StorySceneRef[];
  with_my_lines: StorySceneRef[];
  nothing_to_go_on: StorySceneRef[];
  locked: StorySceneRef[];
  written: number;
}

export interface FillItem {
  scene: StorySceneRef;
  state: 'waiting' | 'writing' | 'written' | 'skipped' | 'failed';
  problem: GenerationProblem | null;
}

export interface FillRun {
  id: string;
  part: string | null;
  within: string | null;
  around_my_lines: boolean;
  state: 'running' | 'finished' | 'stopped' | 'halted';
  items: FillItem[];
}

export interface FillRequest {
  within: string | null;
  around_my_lines: boolean;
}
