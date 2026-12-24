import type { Node as DocNode } from 'prosemirror-model';
import { PluginKey } from 'prosemirror-state';
import { Decoration, DecorationSet } from 'prosemirror-view';
import type { ScriptLayout } from '$lib/scriptTypes.js';
import type { Match } from './find.js';
import { isUnwritten } from './commands.js';
import { linesOf, scenesOf } from './schema.js';
import type { LineInfo } from './sceneSaves.js';

export interface FindState {
  matches: Match[];
  current: number;
}

export interface PageLayout {
  result: ScriptLayout;
  /** Keys of the lines the layout was made from, in order. */
  keys: string[];
}

export interface PageMarks {
  names: Map<string, string>;
  info(nodeId: string, key: string): LineInfo | undefined;
  layout: PageLayout | null;
  find: FindState;
  generating: { nodeId: string; text: string } | null;
  /** Scenes with something to check, marked in the margin. */
  toCheck: ReadonlySet<string>;
}

export interface BreakPlace {
  /** The page that starts here. */
  page: number;
  pos: number;
  /** The cue that names the speaker again when a speech continues over the break. */
  speaker: string | null;
}

interface PlacedLine {
  pos: number;
  size: number;
}

function placeLines(doc: DocNode): Map<string, PlacedLine> {
  const places = new Map<string, PlacedLine>();
  doc.descendants((node, pos) => {
    if (node.type.name !== 'line') return true;
    places.set(String(node.attrs.key), { pos, size: node.content.size });
    return false;
  });
  return places;
}

/** Where each page after the first begins in the text on screen. */
export function breakPlaces(doc: DocNode, layout: PageLayout | null): BreakPlace[] {
  if (!layout) return [];
  const lines = placeLines(doc);
  return layout.result.breaks.flatMap((item) => {
    const line = lines.get(layout.keys[item.element] ?? '');
    if (!line) return [];
    const inside = item.offset > 0 ? 1 + Math.min(item.offset, line.size) : 0;
    return [{ page: item.page, pos: line.pos + inside, speaker: item.speaker ?? null }];
  });
}

export function pageAt(breaks: BreakPlace[], pos: number): number {
  let page = 1;
  for (const place of breaks) {
    if (place.pos > pos) break;
    page = place.page;
  }
  return page;
}

function breakElement({ page, speaker }: BreakPlace): HTMLElement {
  const element = document.createElement('span');
  element.className = speaker ? 'page-break in-speech' : 'page-break';
  element.contentEditable = 'false';
  const end = document.createElement('span');
  end.className = 'page-end';
  if (speaker) end.textContent = '(MORE)';
  const start = document.createElement('span');
  start.className = 'page-start';
  start.dataset.page = `${page}.`;
  if (speaker) start.textContent = speaker;
  element.append(end, start);
  return element;
}

function textElement(className: string, text: string): HTMLElement {
  const element = document.createElement('span');
  element.className = className;
  element.contentEditable = 'false';
  element.textContent = text;
  return element;
}

function classNames(names: Record<string, boolean | undefined>): string {
  return Object.keys(names)
    .filter((name) => names[name])
    .join(' ');
}

const key = new PluginKey<DecorationSet>('pages');

function build(doc: DocNode, marks: PageMarks): DecorationSet {
  const decorations: Decoration[] = [];
  for (const { nodeId, node: scene, pos: scenePos } of scenesOf(doc)) {
    const generating = marks.generating?.nodeId === nodeId;
    const unwritten = isUnwritten(scene) && !generating;
    const unheaded = scene.firstChild?.attrs.kind !== 'scene_heading' || unwritten;
    decorations.push(
      Decoration.node(scenePos, scenePos + scene.nodeSize, {
        class: classNames({
          unwritten,
          unheaded,
          generating,
          'to-check': marks.toCheck.has(nodeId),
        }),
        'data-name': marks.names.get(nodeId) ?? 'New scene',
      }),
    );
    let pos = scenePos + 1;
    for (const line of linesOf(scene)) {
      const size = line.text.length + 2;
      const info = marks.info(nodeId, line.key);
      const parts = line.text.split('\n');
      const written = parts.filter((part) => part.trim() !== '');
      const isAi = (part: string) => info?.ai.has(part.trim()) ?? false;
      const all = written.length > 0 && written.every(isAi);
      const bracketed = line.kind === 'parenthetical' && !line.text.startsWith('(');
      const classes = classNames({ 'by-ai': all, locked: info?.locked, bracketed });
      if (classes) decorations.push(Decoration.node(pos, pos + size, { class: classes }));
      if (!all && written.some(isAi)) {
        let at = pos + 1;
        for (const part of parts) {
          if (isAi(part))
            decorations.push(Decoration.inline(at, at + part.length, { class: 'by-ai' }));
          at += part.length + 1;
        }
      }
      pos += size;
    }
    if (generating && marks.generating) {
      const { text } = marks.generating;
      const label = text || 'Writing this scene';
      decorations.push(
        Decoration.widget(scenePos + scene.nodeSize - 1, () => textElement('streaming', label), {
          key: `stream-${label.length}`,
          side: 1,
        }),
      );
    }
  }
  for (const place of breakPlaces(doc, marks.layout)) {
    decorations.push(
      Decoration.widget(place.pos, () => breakElement(place), {
        key: `page-${place.page}-${place.speaker ?? ''}`,
        side: -1,
        ignoreSelection: true,
      }),
    );
  }
  if (marks.layout) {
    const lines = placeLines(doc);
    for (const index of marks.layout.result.continued) {
      const line = lines.get(marks.layout.keys[index] ?? '');
      if (!line) continue;
      decorations.push(
        Decoration.widget(line.pos + 1 + line.size, () => textElement('contd', " (CONT'D)"), {
          key: 'contd',
          side: 1,
        }),
      );
    }
  }
  marks.find.matches.forEach(({ from, to }, index) => {
    if (to > doc.content.size) return;
    const className = index === marks.find.current ? 'match current' : 'match';
    decorations.push(Decoration.inline(from, to, { class: className }));
  });
  return DecorationSet.create(doc, decorations);
}

export const decoratePages = { key, build, empty: DecorationSet.empty };
