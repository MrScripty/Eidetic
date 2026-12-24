import { expect, it } from 'vitest';
import type { ScriptElement } from '$lib/scriptTypes.js';
import { linesOfPassage } from './passages.js';

const action = (text: string): ScriptElement => ({ kind: 'action', text });

it.each(['Rain.\n', '\nRain.', 'Rain.\n\n', 'Rain. \n '])(
  'keeps the breaks around a line, whoever wrote it: %j',
  (text) => {
    const found = [action('Rain.')];
    expect(linesOfPassage(text, found, false)).toEqual([action(text)]);
    expect(linesOfPassage(text, found, true)).toEqual([action(text)]);
  },
);

it('leaves blank lines the writer typed inside one line of action', () => {
  const text = 'Rain.\n\n\nMore rain.\n';
  expect(linesOfPassage(text, [action('Rain.'), action('More rain.')], false)).toEqual([
    action(text),
  ]);
});

it('divides a passage and gives extra breaks to the line before them', () => {
  const elements: ScriptElement[] = [
    { kind: 'scene_heading', text: 'INT. PIER' },
    action('Rain.'),
    { kind: 'character', text: 'MARA' },
    { kind: 'dialogue', text: 'Late.' },
  ];
  const text = 'INT. PIER\n\nRain.\n\n\nMARA\nLate.\n';
  for (const generated of [true, false]) {
    expect(linesOfPassage(text, elements, generated)).toEqual([
      elements[0],
      action('Rain.\n'),
      elements[2],
      { kind: 'dialogue', text: 'Late.\n' },
    ]);
  }
});

it('does not divide the text of a writer when that would change it', () => {
  const text = 'INT. PIER\nRain.';
  const elements: ScriptElement[] = [{ kind: 'scene_heading', text: 'INT. PIER' }, action('Rain.')];
  expect(linesOfPassage(text, elements, false)).toEqual([action(text)]);
  expect(linesOfPassage(text, elements, true)).toEqual(elements);
  expect(linesOfPassage('MARA  \nLate.', [action('MARA\nLate.')], false)).toEqual([
    action('MARA  \nLate.'),
  ]);
});
