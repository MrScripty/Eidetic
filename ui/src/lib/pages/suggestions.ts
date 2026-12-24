import type { Node as DocNode } from 'prosemirror-model';
import type { Caret } from './commands.js';

export interface Suggestions {
  options: string[];
  /** The part already typed, which a chosen option replaces. */
  typed: string;
}

const MAX_OPTIONS = 6;
const TIMES = ['DAY', 'NIGHT', 'MORNING', 'EVENING', 'DAWN', 'DUSK', 'CONTINUOUS', 'LATER'];

/** The speaker's name without extensions such as (V.O.) or (CONT'D). */
export function speakerName(cue: string): string {
  return cue
    .replace(/\s*\(.*$/, '')
    .trim()
    .toUpperCase();
}

const HEADING = /^((?:int\.?\/ext|ext\.?\/int|i\/e|int|ext|est)\.?\s+)(.*)$/i;

export function headingLocation(heading: string): string {
  const place = HEADING.exec(heading.trim())?.[2] ?? '';
  return place
    .replace(/\s+-\s+[^-]*$/, '')
    .trim()
    .toUpperCase();
}

function mostUsed(names: string[]): string[] {
  const counts = new Map<string, number>();
  for (const name of names) if (name) counts.set(name, (counts.get(name) ?? 0) + 1);
  return [...counts].sort((a, b) => b[1] - a[1]).map(([name]) => name);
}

function match(typed: string, names: string[]): Suggestions | null {
  const start = typed.toUpperCase();
  const options = [...new Set(names)]
    .filter((name) => name.startsWith(start) && name !== start)
    .slice(0, MAX_OPTIONS);
  return options.length > 0 ? { options, typed } : null;
}

/** Complete the character, location or time of day at the caret. */
export function suggestionsFor(
  caret: Caret,
  doc: DocNode,
  known: { characters: string[]; locations: string[] },
): Suggestions | null {
  const { kind, line, offset } = caret;
  const typed = line.textContent;
  if (offset !== typed.length || typed.trim() === '') return null;
  const texts: string[] = [];
  doc.descendants((node) => {
    if (node.type.name !== 'line') return true;
    if (node !== line && node.attrs.kind === kind) texts.push(node.textContent);
    return false;
  });
  const upper = (names: string[]) => names.map((name) => name.trim().toUpperCase());
  if (kind === 'character') {
    return match(typed, [...mostUsed(texts.map(speakerName)), ...upper(known.characters)]);
  }
  if (kind !== 'scene_heading') return null;
  const place = HEADING.exec(typed)?.[2];
  if (place === undefined) return null;
  const time = /\s-\s*(\S*)$/.exec(place);
  if (time) return match(time[1] ?? '', TIMES);
  if (place === '') return null;
  return match(place, [...mostUsed(texts.map(headingLocation)), ...upper(known.locations)]);
}
