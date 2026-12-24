import type { ScriptBlockKind } from '$lib/scriptTypes.js';

export const ELEMENTS: { kind: ScriptBlockKind; label: string }[] = [
  { kind: 'scene_heading', label: 'Scene heading' },
  { kind: 'action', label: 'Action' },
  { kind: 'character', label: 'Character' },
  { kind: 'parenthetical', label: 'Parenthetical' },
  { kind: 'dialogue', label: 'Dialogue' },
  { kind: 'transition', label: 'Transition' },
  { kind: 'shot', label: 'Shot' },
  { kind: 'note', label: 'Note' },
];

/** The element a writer most often wants after finishing this one. */
export function afterEnter(kind: ScriptBlockKind): ScriptBlockKind {
  switch (kind) {
    case 'character':
    case 'parenthetical':
      return 'dialogue';
    case 'transition':
      return 'scene_heading';
    default:
      return 'action';
  }
}

/** Tab at the end of a finished element starts its usual companion. */
export function afterTab(kind: ScriptBlockKind): ScriptBlockKind {
  switch (kind) {
    case 'character':
    case 'dialogue':
      return 'parenthetical';
    case 'parenthetical':
      return 'dialogue';
    case 'scene_heading':
      return 'action';
    default:
      return 'character';
  }
}

const CYCLE: ScriptBlockKind[] = [
  'action',
  'character',
  'parenthetical',
  'dialogue',
  'transition',
  'scene_heading',
];

/** Tab on an empty line changes what the line is. */
export function cycleElement(kind: ScriptBlockKind, step: 1 | -1): ScriptBlockKind {
  const at = CYCLE.indexOf(kind);
  if (at < 0) return 'action';
  return CYCLE[(at + step + CYCLE.length) % CYCLE.length] ?? 'action';
}

export function startsHeading(text: string): boolean {
  return /^(int\.?\/ext|ext\.?\/int|i\/e|int|ext|est)[. ]/i.test(text);
}
