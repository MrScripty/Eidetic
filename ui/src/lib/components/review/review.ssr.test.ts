import { beforeEach, expect, it, vi } from 'vitest';
import { render } from 'svelte/server';
import { changedSegment, question, statement } from '$lib/storyReview.fixture.js';
import type { ChangedScene } from '$lib/stores/toCheck.svelte.js';
import { clearToCheck, toCheckState } from '$lib/stores/toCheck.svelte.js';
import { resetEditorState, startGeneration } from '$lib/stores/editor.svelte.js';
import QuestionCard from './QuestionCard.svelte';
import SceneFitNotice from './SceneFitNotice.svelte';
import StatementEditor from './StatementEditor.svelte';
import ToCheckPanel from './ToCheckPanel.svelte';

const script = vi.hoisted(() => ({ segments: [] as unknown[] }));
vi.mock('$lib/stores/scriptDocumentProjection.svelte.js', async (original) => ({
  ...(await original<object>()),
  getCachedScriptDocumentProjection: () => ({ payload: { segments: script.segments } }),
}));

const words = (body: string) =>
  body
    .replace(/<!--.*?-->/g, '')
    .replace(/<[^>]+>/g, ' ')
    .replace(/&nbsp;/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
const card = (props = question()) =>
  words(render(QuestionCard, { props: { question: props } }).body);

beforeEach(() => {
  clearToCheck();
  resetEditorState();
  script.segments = [];
});

it('says who wants what, where, what each answer does and what it touches', () => {
  const body = card();
  for (const text of [
    'The AI wants Mara Voss is dead in Harbour',
    'But the story has Mara Voss is alive You decided this, and it holds from the start',
    'Keep “alive” Nothing changes. That scene was written without it.',
    'Use “dead” Later scenes follow it.',
    'Kitchen was written with this in mind',
    'Pier has Mara Voss in it',
  ]) {
    expect(body).toContain(text);
  }
  // Alive or dead: there is nothing else to choose.
  expect(body).not.toContain('something else');
  const held = question();
  held.wants.edit = { ...held.wants.edit, kind: 'location', only_choices: false };
  expect(card(held)).toContain('Neither, it is something else');
  expect(body).not.toMatch(/\bF\d|\bfact\b|receipt|retire|projection/i);
});

it('quotes the line that disagrees and does not promise to change it', () => {
  const own = question();
  own.wants.origin = { type: 'line', text: 'They bury Mara & weep.' };
  const body = card(own);
  expect(body).toContain('Your line says');
  expect(body).toContain('They bury Mara &amp; weep.');
  expect(body).toContain('Your line is not changed, so correct it if it is wrong.');
});

it('asks plainly when the other side is gone, and when both values look alike', () => {
  const gone = card(question({ still_established: false }));
  expect(gone).toContain('What this disagreed with has changed since.');
  expect(gone).toContain('Leave it out');
  expect(gone).not.toContain('Keep “alive”');
  const same = question();
  same.wants.edit.value = 'alive';
  expect(card(same)).toContain('Keep what the story has');
});

it('shows what a scene was written from beside what holds now', () => {
  const props = { scene: changedSegment() as ChangedScene };
  const { body } = render(SceneFitNotice, { props });
  expect(words(body)).toContain('Mara Voss holds Brass Key');
  expect(words(body)).toContain('Jonas Lind holds Brass Key');
  expect(body).not.toMatch(/disabled[^>]*>Write it again/);
  startGeneration('elsewhere');
  expect(render(SceneFitNotice, { props }).body).toMatch(/disabled[^>]*>Write it again/);
});

it('names the scenes that came near a scene or left', () => {
  const scene = changedSegment() as ChangedScene;
  scene.impact.causes = [
    {
      dependency_id: 'generation.B.context',
      input: { kind: 'timeline_node', node_id: 'node.B' },
      consumed_revision_event_id: 'old',
      current_revision_event_id: 'new',
      reason: 'context_changed',
      input_excerpt: 'Now nearby: E. No longer nearby: A.',
    },
  ];
  const text = words(render(SceneFitNotice, { props: { scene } }).body);
  expect(text).toContain('The scenes around this one changed. Now nearby: E. No longer nearby: A.');
});

it('offers only valid values where only some are, and links the label to the field', () => {
  const props = { statement: statement(), busy: false, onsave: async () => null, oncancel() {} };
  const { body } = render(StatementEditor, { props });
  expect(body.match(/<option/g)).toHaveLength(2);
  const id = /<label for="([^"]+)"/.exec(body)?.[1];
  expect(body).toContain(`<select id="${id}"`);
});

it('has a loading, an empty, an error and a full state', () => {
  const panel = () => words(render(ToCheckPanel).body);
  expect(panel()).toContain('Looking through the story');
  toCheckState.loaded = true;
  expect(panel()).toContain('Nothing needs you.');
  toCheckState.error = 'The file is gone.';
  expect(panel()).toContain('The questions could not be read. The file is gone.');
  toCheckState.error = null;
  toCheckState.questions = [question()];
  script.segments = [changedSegment()];
  const full = panel();
  expect(full).toContain('Which one is right?');
  expect(full).toContain('Scenes that may no longer fit');
  expect(full).not.toContain('Nothing needs you.');
});
