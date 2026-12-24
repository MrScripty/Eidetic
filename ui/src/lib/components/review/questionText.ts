import type { StoryQuestion, StoryStatement } from '$lib/storyReviewTypes.js';

const SHORT = 32;

/** Who says it, as the start of a sentence about the statement. */
export function whoSays({ origin }: StoryStatement): string {
  switch (origin.type) {
    case 'writer':
      return 'You decided this';
    case 'ai':
      return 'The AI decided this';
    case 'line':
      return 'You wrote this line';
    case 'note':
      return 'Your note says so';
  }
}

export function newSide({ wants }: StoryQuestion): string {
  switch (wants.origin.type) {
    case 'ai':
      return 'The AI wants';
    case 'line':
      return 'Your line says';
    case 'note':
      return 'Your note says';
    case 'writer':
      return 'You wanted';
  }
}

function named(value: string): string | null {
  return value !== '' && value.length <= SHORT ? `“${value}”` : null;
}

export interface Answer {
  label: string;
  effect: string;
}

/** What each answer is called and what it does. */
export function answersTo(question: StoryQuestion): { keep: Answer; use: Answer } {
  const { wants, established, still_established: stands } = question;
  const fromAi = wants.origin.type === 'ai';
  const old = established && stands ? named(established.edit.value) : null;
  const next = named(wants.edit.value);
  const different = old !== next;
  const where = wants.scene ? 'That scene' : 'The scene';
  return {
    keep: {
      label:
        established && stands
          ? old && different
            ? `Keep ${old}`
            : 'Keep what the story has'
          : 'Leave it out',
      effect: fromAi
        ? `Nothing changes. ${where} was written without it.`
        : `The story stays as it is. Your ${wants.origin.type} is not changed, so correct it if it is wrong.`,
    },
    use: {
      label: next && different ? `Use ${next}` : 'Use the new one',
      effect: fromAi
        ? `Later scenes follow it. ${where} was written without it, so it will be listed to write again.`
        : 'Later scenes follow it.',
    },
  };
}
