/** Mirrors `crates/core/src/contracts/story_review.rs`. */
export interface StorySceneRef {
  node_id: string;
  title: string;
}

export type StoryStatementOrigin =
  | { type: 'writer' }
  | { type: 'ai' }
  | { type: 'line'; text: string }
  | { type: 'note' };

export interface StoryValueEdit {
  kind: string;
  /** Who or what the statement is about, which a change keeps. */
  about: string;
  value: string;
  /** Values to pick from, or to suggest when any text will do. */
  choices?: string[];
  only_choices: boolean;
}

export interface StoryStatement {
  fact: number;
  /** Sent back with a change, which is refused if this is out of date. */
  event_id: string;
  says: string;
  origin: StoryStatementOrigin;
  /** The scene it is true from. Null means from the start of the story. */
  scene: StorySceneRef | null;
  edit: StoryValueEdit;
}

export type StoryTouchReason = { type: 'written_from_it' } | { type: 'mentions'; name: string };

export interface StoryTouchedScene {
  scene: StorySceneRef;
  reason: StoryTouchReason;
}

export interface StoryQuestion {
  wants: StoryStatement;
  established: StoryStatement | null;
  still_established: boolean;
  scenes: StoryTouchedScene[];
}

export interface StoryQuestionList {
  questions: StoryQuestion[];
}

export interface SceneStatements {
  scene: StorySceneRef;
  statements: StoryStatement[];
}

export interface AnswerStoryQuestionCommand {
  fact: number;
  expected_event_id: string;
  accept: boolean;
  expected_against_event_id?: string;
}

export interface ChangeStoryFactCommand {
  fact: number;
  expected_event_id: string;
  value: string;
}

export interface RetireStoryFactCommand {
  fact: number;
  expected_event_id: string;
}

export interface KeepWrittenSceneCommand {
  segment_id: string;
  generation_event_id: string;
  seen: string[];
}
