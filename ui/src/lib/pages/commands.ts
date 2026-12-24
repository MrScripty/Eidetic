import {
  Selection,
  TextSelection,
  type Command,
  type EditorState,
  type Transaction,
} from 'prosemirror-state';
import type { Node as DocNode } from 'prosemirror-model';
import type { ScriptBlockKind } from '$lib/scriptTypes.js';
import { afterEnter, afterTab, cycleElement, startsHeading } from './elements.js';
import { createLineKey, findScene, lineNode, scenesOf, type ScenePosition } from './schema.js';

export interface Caret {
  scene: ScenePosition;
  line: DocNode;
  kind: ScriptBlockKind;
  /** Index of the line in its scene. */
  index: number;
  /** Position before the line node. */
  pos: number;
  offset: number;
}

export function caretOf(state: EditorState): Caret | null {
  const { $head } = state.selection;
  if ($head.depth < 2) return null;
  const node = $head.node(1);
  return {
    scene: { nodeId: String(node.attrs.nodeId), node, pos: $head.before(1), index: $head.index(0) },
    line: $head.node(2),
    kind: $head.node(2).attrs.kind as ScriptBlockKind,
    index: $head.index(1),
    pos: $head.before(2),
    offset: $head.parentOffset,
  };
}

function setKind(tr: Transaction, pos: number, node: DocNode, kind: ScriptBlockKind): Transaction {
  return tr.setNodeMarkup(pos, null, { ...node.attrs, kind });
}

/**
 * Delete the selection without removing or joining scenes. Returns the position
 * where typing continues.
 */
export function deleteWithinScenes(tr: Transaction): number {
  const { from, to } = tr.selection;
  const touched = scenesOf(tr.doc).filter(
    ({ pos, node }) => pos < to && pos + node.nodeSize > from,
  );
  for (const { pos, node } of touched.reverse()) {
    const start = Math.max(from, pos + 2);
    const end = Math.min(to, pos + node.nodeSize - 2);
    if (end <= start) continue;
    const $start = tr.doc.resolve(start);
    const $end = tr.doc.resolve(end);
    const later = $start.before(2) !== $end.before(2);
    if (later && $start.parentOffset === 0 && $end.parentOffset < $end.parent.content.size) {
      // The first line goes whole, so what is left of the last keeps its kind.
      tr.delete($end.start(2), end).delete($start.before(2), $end.before(2));
    } else {
      tr.delete(start, end);
    }
  }
  const at = Selection.near(tr.doc.resolve(tr.mapping.map(from, -1)), 1);
  tr.setSelection(TextSelection.create(tr.doc, at.from));
  return at.from;
}

export const deleteSelection: Command = (state, dispatch) => {
  if (state.selection.empty) return false;
  if (dispatch) {
    const tr = state.tr;
    deleteWithinScenes(tr);
    dispatch(tr.scrollIntoView());
  }
  return true;
};

/** Set the element type of every selected line. */
export function setElement(kind: ScriptBlockKind): Command {
  return (state, dispatch) => {
    const tr = state.tr;
    state.doc.nodesBetween(state.selection.from, state.selection.to, (node, pos) => {
      if (node.type.name !== 'line') return true;
      if (node.attrs.kind !== kind) setKind(tr, pos, node, kind);
      return false;
    });
    dispatch?.(tr.scrollIntoView());
    return true;
  };
}

/** Finish this element and start the next one. */
export function nextElement(choose: (kind: ScriptBlockKind) => ScriptBlockKind): Command {
  return (state, dispatch) => {
    const tr = state.tr;
    if (!state.selection.empty) deleteWithinScenes(tr);
    const $at = tr.selection.$head;
    if ($at.depth < 2) return false;
    const line = $at.node(2);
    const kind = line.attrs.kind as ScriptBlockKind;
    const pos = $at.before(2);
    if (line.content.size === 0) {
      // Enter on an empty line steps back to action. It never piles up blanks.
      if (kind === 'action') return true;
      dispatch?.(setKind(tr, pos, line, 'action').scrollIntoView());
      return true;
    }
    if ($at.parentOffset === 0) {
      // Make room above. The words below keep their identity.
      tr.insert(pos, lineNode({ kind, text: '' }));
      tr.setSelection(TextSelection.create(tr.doc, pos + 1));
    } else {
      const next = $at.parentOffset === line.content.size ? choose(kind) : kind;
      tr.split($at.pos, 1, [{ type: line.type, attrs: { kind: next, key: createLineKey() } }]);
    }
    dispatch?.(tr.scrollIntoView());
    return true;
  };
}

export const enter = nextElement(afterEnter);

export function tab(step: 1 | -1): Command {
  return (state, dispatch, view) => {
    const caret = caretOf(state);
    if (!caret) return false;
    const { line, kind } = caret;
    const atEnd = state.selection.empty && caret.offset === line.content.size;
    if (step === 1 && atEnd && line.content.size > 0) {
      return nextElement(afterTab)(state, dispatch, view);
    }
    return setElement(cycleElement(kind, step))(state, dispatch, view);
  };
}

/** Backspace on an empty typed element returns it to action before joining. */
export const backspaceElement: Command = (state, dispatch) => {
  const caret = caretOf(state);
  if (!caret || !state.selection.empty || caret.offset !== 0) return false;
  if (caret.line.content.size === 0 && caret.kind !== 'action') {
    dispatch?.(setKind(state.tr, caret.pos, caret.line, 'action'));
    return true;
  }
  // The start of a scene is a boundary, not a line to join.
  return caret.index === 0;
};

export const forwardDelete: Command = (state) => {
  const caret = caretOf(state);
  return Boolean(
    caret &&
    state.selection.empty &&
    caret.offset === caret.line.content.size &&
    caret.index === caret.scene.node.childCount - 1,
  );
};

export function lineBreak(): Command {
  return (state, dispatch) => {
    const tr = state.tr;
    if (!state.selection.empty) deleteWithinScenes(tr);
    // A line without words is not saved, so it takes no break.
    if (tr.selection.$from.parent.textContent.trim() === '') return true;
    dispatch?.(tr.insertText('\n').scrollIntoView());
    return true;
  };
}

export function selectSceneEnd(tr: Transaction, scene: ScenePosition): Transaction {
  return tr
    .setSelection(TextSelection.create(tr.doc, scene.pos + scene.node.nodeSize - 2))
    .scrollIntoView();
}

export function isUnwritten(scene: DocNode): boolean {
  return scene.textContent.trim() === '';
}

/** Put the caret in the next scene without text, starting again from the top. */
export const nextUnwrittenScene: Command = (state, dispatch) => {
  const scenes = scenesOf(state.doc);
  const at = caretOf(state)?.scene.index ?? 0;
  const target =
    scenes.find((scene, index) => index > at && isUnwritten(scene.node)) ??
    scenes.find((scene, index) => index !== at && isUnwritten(scene.node));
  if (!target) return false;
  dispatch?.(selectSceneEnd(state.tr, target));
  return true;
};

/** A line that begins like a heading becomes one as it is typed. */
export function headingAsTyped(tr: Transaction): Transaction | null {
  const { $head, empty } = tr.selection;
  if (!empty || $head.depth < 2) return null;
  const line = $head.node(2);
  if (line.attrs.kind !== 'action' || $head.parentOffset > 9) return null;
  if (!startsHeading(line.textContent) || line.textContent.length > 9) return null;
  return setKind(tr, $head.before(2), line, 'scene_heading');
}

/**
 * Lines from a later heading onward become their own scene. Only the document
 * changes here; the caller saves the new clip.
 */
export function divideScene(
  tr: Transaction,
  nodeId: string,
  fromLine: number,
  newNodeId: string,
): Transaction | null {
  const scene = findScene(tr.doc, nodeId);
  if (!scene || fromLine <= 0 || fromLine > scene.node.childCount) return null;
  let at = scene.pos + 1;
  for (let index = 0; index < fromLine; index += 1) at += scene.node.child(index).nodeSize;
  if (fromLine === scene.node.childCount) {
    const end = scene.pos + scene.node.nodeSize;
    const added = scene.node.type.create(
      { nodeId: newNodeId },
      lineNode({ kind: 'scene_heading', text: '' }),
    );
    tr.insert(end, added);
    return tr.setSelection(TextSelection.create(tr.doc, end + 2));
  }
  return tr.split(at, 1, [{ type: scene.node.type, attrs: { nodeId: newNodeId } }]);
}
