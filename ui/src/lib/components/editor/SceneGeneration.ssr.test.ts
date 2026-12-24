import { expect, it } from 'vitest';
import { render } from 'svelte/server';
import type { GenerationProblemKind } from '$lib/generationProblem.js';
import SceneGeneration from './SceneGeneration.svelte';

const base = {
  hasSomethingToGoOn: true,
  level: 'scene',
  locked: false,
  generating: false,
  busyElsewhere: false,
  tokenCount: 0,
  problem: null,
  ongenerate() {},
  onnext() {},
};
const show = (props: object) => render(SceneGeneration, { props: { ...base, ...props } }).body;
const refused = (kind: GenerationProblemKind, message = 'internal words') =>
  show({ problem: { kind, message } });

it('needs a line or a note, and says that either will do', () => {
  expect(show({})).not.toMatch(/disabled[^>]*>\s*Write the rest/);
  const empty = show({ hasSomethingToGoOn: false });
  expect(empty).toMatch(/disabled[^>]*>\s*Write the rest/);
  expect(empty).toContain('Write one line on the page, or a note about what happens.');
});

it.each([
  ['nothing_to_go_on', 'There is nothing to write from yet', 'Write a note'],
  ['locked', 'This clip is locked', 'Unlock it'],
  ['too_large', 'This is more than the model can read at once', 'Open the AI settings'],
  ['model_unavailable', 'The AI model did not answer', 'Open the AI settings'],
  ['story_changed', 'The story changed while the AI was writing', 'Try again'],
] as const)('turns %s into a next step', (kind, title, step) => {
  const body = refused(kind);
  expect(body).toContain('role="alert"');
  expect(body).toContain(title);
  expect(body).toContain(step);
});

it('keeps the figures of a scene that is too large, and hides a problem while writing', () => {
  expect(refused('too_large', 'It needs 9,000 tokens.')).toContain('It needs 9,000 tokens.');
  const body = show({ generating: true, problem: { kind: 'stopped', message: '' } });
  expect(body).not.toContain('role="alert"');
});

it('has one button in the section, which keeps the focus while the AI writes', () => {
  const section = (body: string) => /<section[\s\S]*<\/section>/.exec(body)?.[0] ?? '';
  expect(section(refused('locked')).match(/<button/g)).toHaveLength(1);
  const writing = section(show({ generating: true }));
  expect(writing).toContain('aria-disabled="true"');
  expect(writing).not.toMatch(/ disabled/);
});
