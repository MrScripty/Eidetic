import { createCommandId } from './commandTransport.js';
import { invokeDesktop } from './desktopTransport.js';
import type {
  AnswerStoryQuestionCommand,
  ChangeStoryFactCommand,
  KeepWrittenSceneCommand,
  RetireStoryFactCommand,
  SceneStatements,
  StoryQuestionList,
  StoryTouchedScene,
} from './storyReviewTypes.js';

function send(name: string, payload: object): Promise<void> {
  return invokeDesktop(name, { command: { id: createCommandId(), payload } });
}

export function getStoryQuestions(): Promise<StoryQuestionList> {
  return invokeDesktop('projection_story_questions');
}

/** What a scene decided, for the scene itself or for one of its beats. */
export function getSceneStatements(nodeId: string): Promise<SceneStatements> {
  return invokeDesktop('projection_scene_statements', { nodeId });
}

/** The written scenes that a change to this statement matters to. */
export function getTouchedScenes(fact: number): Promise<StoryTouchedScene[]> {
  return invokeDesktop('projection_story_touched_scenes', { fact });
}

export function answerStoryQuestion(command: AnswerStoryQuestionCommand): Promise<void> {
  return send('command_story_question_answer', command);
}

export function changeStoryFact(command: ChangeStoryFactCommand): Promise<void> {
  return send('command_story_fact_change', command);
}

export function retireStoryFact(command: RetireStoryFactCommand): Promise<void> {
  return send('command_story_fact_retire', command);
}

/** Say that a written scene still fits, whatever changed since. */
export function keepWrittenScene(command: KeepWrittenSceneCommand): Promise<void> {
  return send('command_script_scene_keep', command);
}
