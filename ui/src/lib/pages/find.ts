import type { Node as DocNode } from 'prosemirror-model';
import type { Transaction } from 'prosemirror-state';

export interface Match {
  from: number;
  to: number;
  /** The line the match is in. */
  key: string;
}

/** Every occurrence of the words, ignoring case. */
export function findMatches(doc: DocNode, query: string): Match[] {
  if (query === '') return [];
  // An expression keeps positions right where lower-casing changes a length.
  const pattern = new RegExp(query.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'giu');
  const matches: Match[] = [];
  doc.descendants((node, pos) => {
    if (node.type.name !== 'line') return true;
    for (const found of node.textContent.matchAll(pattern)) {
      const from = pos + 1 + found.index;
      matches.push({ from, to: from + found[0].length, key: String(node.attrs.key) });
    }
    return false;
  });
  return matches;
}

/** Replace the given matches as one step, so one undo restores them all. */
export function replaceMatches(tr: Transaction, matches: Match[], text: string): Transaction {
  for (const { from, to } of [...matches].reverse()) {
    if (text === '') tr.delete(from, to);
    else tr.insertText(text, from, to);
  }
  return tr;
}
