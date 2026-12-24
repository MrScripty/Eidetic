import { EditorState, TextSelection, type Command } from 'prosemirror-state';
import { describe, expect, it } from 'vitest';
import type { ScriptBlockKind } from '$lib/scriptTypes.js';
import {
  backspaceElement,
  caretOf,
  deleteSelection,
  divideScene,
  enter,
  headingAsTyped,
  lineBreak,
  nextUnwrittenScene,
  setElement,
  tab,
} from './commands.js';
import { findMatches, replaceMatches } from './find.js';
import { linesOf, sceneNode, scenesOf, schema } from './schema.js';
import { suggestionsFor } from './suggestions.js';

type Draft = [ScriptBlockKind, string];

/** `|` marks the caret, or the two ends of a selection. */
function script(...scenes: Draft[][]): EditorState {
  let key = 0;
  const doc = schema.nodes.doc.create(
    null,
    scenes.map((lines, index) =>
      sceneNode(
        `scene-${index + 1}`,
        lines.map(([kind, text]) => ({ key: `k${++key}`, kind, text })),
      ),
    ),
  );
  let state = EditorState.create({ doc });
  const marks: number[] = [];
  const tr = state.tr;
  doc.descendants((node, pos) => {
    if (!node.isText) return;
    for (const found of node.text!.matchAll(/\|/g)) marks.push(pos + found.index);
  });
  [...marks].reverse().forEach((pos) => tr.delete(pos, pos + 1));
  if (marks.length > 0) {
    const [from, to = from] = marks.map((pos, index) => pos - index);
    tr.setSelection(TextSelection.create(tr.doc, from!, to));
  }
  state = state.apply(tr);
  return state;
}

function run(state: EditorState, command: Command): EditorState {
  let next = state;
  command(state, (tr) => (next = state.apply(tr)));
  return next;
}

function read(state: EditorState): Draft[][] {
  return scenesOf(state.doc).map(({ node }) =>
    linesOf(node).map(({ kind, text }): Draft => [kind, text]),
  );
}

describe('element keys', () => {
  it.each<[ScriptBlockKind, ScriptBlockKind, ScriptBlockKind]>([
    ['scene_heading', 'action', 'action'],
    ['action', 'action', 'character'],
    ['character', 'dialogue', 'parenthetical'],
    ['parenthetical', 'dialogue', 'dialogue'],
    ['dialogue', 'action', 'parenthetical'],
    ['transition', 'scene_heading', 'character'],
  ])('after %s, Enter starts %s and Tab starts %s', (kind, afterEnter, afterTab) => {
    const state = script([[kind, 'Words|']]);
    expect(read(run(state, enter))).toEqual([
      [
        [kind, 'Words'],
        [afterEnter, ''],
      ],
    ]);
    expect(read(run(state, tab(1)))).toEqual([
      [
        [kind, 'Words'],
        [afterTab, ''],
      ],
    ]);
  });

  it('splits an element in place, and makes room above without moving its identity', () => {
    const split = run(script([['dialogue', 'One |two']]), enter);
    expect(read(split)).toEqual([
      [
        ['dialogue', 'One '],
        ['dialogue', 'two'],
      ],
    ]);
    const above = run(script([['action', '|Words']]), enter);
    expect(
      linesOf(scenesOf(above.doc)[0]!.node).map(({ key, text }) => [key === 'k1', text]),
    ).toEqual([
      [false, ''],
      [true, 'Words'],
    ]);
  });

  it('never piles up blank lines, and Backspace undoes the element before the line', () => {
    let state = script([['character', 'MARA|']]);
    state = run(run(state, enter), enter);
    expect(read(state)[0]).toEqual([
      ['character', 'MARA'],
      ['action', ''],
    ]);
    expect(read(run(state, enter))).toEqual(read(state));
    state = run(state, setElement('transition'));
    expect(read(run(state, backspaceElement))[0]).toEqual([
      ['character', 'MARA'],
      ['action', ''],
    ]);
  });

  it('turns a typed heading into a scene heading', () => {
    const state = script([['action', 'int. |']]);
    expect(read(state.apply(headingAsTyped(state.tr)!))).toEqual([[['scene_heading', 'int. ']]]);
    const word = script([['action', 'interior|']]);
    expect(headingAsTyped(word.tr)).toBeNull();
  });
});

describe('scenes', () => {
  const three = () =>
    script(
      [['action', 'One li|ne.']],
      [
        ['scene_heading', 'INT. TWO'],
        ['action', 'Mid|dle.'],
      ],
    );

  it('deletes across scenes without joining or removing them', () => {
    const state = run(three(), deleteSelection);
    expect(read(state)).toEqual([[['action', 'One li']], [['action', 'dle.']]]);
    expect(scenesOf(state.doc).map(({ nodeId }) => nodeId)).toEqual(['scene-1', 'scene-2']);
  });

  it('keeps the element that is left when the selection began at the start of a line', () => {
    const left = (...lines: Draft[]) => read(run(script(lines), deleteSelection))[0];
    expect(left(['character', '|MARA'], ['dialogue', 'Wait| here.'])).toEqual([
      ['dialogue', ' here.'],
    ]);
    expect(left(['action', 'Rain| falls.'], ['character', 'MA|RA'])).toEqual([
      ['action', 'RainRA'],
    ]);
    expect(left(['character', '|MARA'], ['dialogue', 'Wait.|'])).toEqual([['character', '']]);
  });

  it('keeps Backspace at the start of a scene inside that scene', () => {
    const state = script([['action', 'One.']], [['action', '|Two.']]);
    expect(backspaceElement(state)).toBe(true);
    expect(read(run(state, backspaceElement))).toEqual(read(state));
  });

  it('moves to the next scene without text and wraps to the first', () => {
    const state = script([['action', '']], [['action', 'Wri|tten']], [['action', '']]);
    const next = run(state, nextUnwrittenScene);
    expect(caretOf(next)?.scene.nodeId).toBe('scene-3');
    expect(caretOf(run(next, nextUnwrittenScene))?.scene.nodeId).toBe('scene-1');
    expect(nextUnwrittenScene(script([['action', 'All| done']]))).toBe(false);
  });

  it('divides a scene at a heading and keeps the caret in its words', () => {
    const state = script([
      ['action', 'Before.'],
      ['scene_heading', 'EXT. PIER'],
      ['action', 'Af|ter.'],
    ]);
    const next = state.apply(divideScene(state.tr, 'scene-1', 1, 'scene-new')!);
    expect(read(next)).toEqual([
      [['action', 'Before.']],
      [
        ['scene_heading', 'EXT. PIER'],
        ['action', 'After.'],
      ],
    ]);
    expect(caretOf(next)).toMatchObject({ scene: { nodeId: 'scene-new' }, offset: 2 });
    expect(divideScene(state.tr, 'scene-1', 0, 'x')).toBeNull();
  });
});

describe('find and replace', () => {
  it('finds text as written, whatever its case, and treats symbols literally', () => {
    const { doc } = script([['action', 'İzmir. A.M. or am? a.m.']]);
    expect(findMatches(doc, 'a.m.').map(({ from, to }) => doc.textBetween(from, to))).toEqual([
      'A.M.',
      'a.m.',
    ]);
    expect(findMatches(doc, '')).toEqual([]);
  });

  it('replaces every match in one step, with longer, shorter or no text', () => {
    const state = script([['action', 'cake cake']], [['dialogue', 'Cake!']]);
    const replaced = (text: string) =>
      read(state.apply(replaceMatches(state.tr, findMatches(state.doc, 'cake'), text)));
    expect(replaced('pie')).toEqual([[['action', 'pie pie']], [['dialogue', 'pie!']]]);
    expect(replaced('')).toEqual([[['action', ' ']], [['dialogue', '!']]]);
  });
});

describe('suggestions', () => {
  const known = { characters: ['Mara Voss'], locations: ['Harbour office'] };
  const suggest = (...lines: Draft[]) => {
    const state = script(lines);
    return suggestionsFor(caretOf(state)!, state.doc, known)?.options ?? null;
  };

  it('completes speakers from the script first, then the story bible', () => {
    expect(
      suggest(['character', 'MAX (V.O.)'], ['character', "MAX (CONT'D)"], ['character', 'ma|']),
    ).toEqual(['MAX', 'MARA VOSS']);
    expect(suggest(['character', 'MARA VOSS|'])).toBeNull();
    expect(suggest(['action', 'ma|'])).toBeNull();
  });

  it('completes the location and then the time of day', () => {
    expect(
      suggest(['scene_heading', 'EXT. HARBOUR WALL - DAY'], ['scene_heading', 'INT. har|']),
    ).toEqual(['HARBOUR WALL', 'HARBOUR OFFICE']);
    expect(suggest(['scene_heading', 'INT. HARBOUR OFFICE - n|'])).toEqual(['NIGHT']);
  });
});

it('breaks a line that has words, and takes no break it could not save', () => {
  expect(read(run(script([['action', 'Rain.|']]), lineBreak()))).toEqual([[['action', 'Rain.\n']]]);
  const empty = script([['action', '|']]);
  expect(run(empty, lineBreak())).toBe(empty);
});
