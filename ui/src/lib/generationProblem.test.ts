import { expect, it } from 'vitest';
import { adviceFor, problemOf } from './generationProblem.js';

it('explains a draft that came too late without the words of the program', () => {
  const error = new Error(
    'generation target changed; saved screenplay was preserved, generate again from current context',
    { cause: { kind: 'conflict', reason: 'story_changed' } },
  );
  expect(adviceFor(problemOf(error))).toEqual({
    title: 'The story changed while the AI was writing',
    text: 'Its draft was based on the old version, so it was not used.',
    next: 'again',
  });
});

it('shows any other message as a sentence', () => {
  const text = (message: string) => adviceFor({ kind: 'failed', message }).text;
  expect(text('the disk is full')).toBe('The disk is full.');
  expect(text('Is the disk full?')).toBe('Is the disk full?');
  expect(text('')).toBe('Nothing in the script was changed.');
});
