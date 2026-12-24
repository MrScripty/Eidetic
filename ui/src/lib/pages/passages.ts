import type { ScriptElement } from '$lib/scriptTypes.js';

/**
 * The lines a saved action block becomes on the page. The backend finds the
 * elements in it but not the breaks around them, so those are put back here:
 * what the writer typed must survive a reload and the next save.
 *
 * Text the writer typed is divided only where every character is kept. An AI
 * passage is always divided, because it holds a whole scene.
 */
export function linesOfPassage(
  text: string,
  elements: ScriptElement[],
  generated: boolean,
): ScriptElement[] {
  const whole: ScriptElement[] = [{ kind: 'action', text }];
  const prose = elements.every(({ kind }) => kind === 'action');
  if (elements.length === 0 || (prose && (!generated || elements.length === 1))) return whole;
  const lines: ScriptElement[] = [];
  let at = 0;
  for (const { kind, text: words } of elements) {
    const start = text.indexOf(words, at);
    const gap = start < 0 ? 'lost' : text.slice(at, start);
    const usual = kind === 'dialogue' || kind === 'parenthetical' ? '\n' : '\n\n';
    const previous = lines.at(-1);
    if (gap.trim() !== '' || (previous && !generated && !gap.startsWith(usual))) {
      return generated ? elements : whole;
    }
    // Breaks beyond the usual ones belong to the line before them.
    if (previous) previous.text += gap.slice(usual.length);
    lines.push({ kind, text: previous ? words : gap + words });
    at = start + words.length;
  }
  const last = lines.at(-1);
  if (last) last.text += text.slice(at);
  return lines;
}
