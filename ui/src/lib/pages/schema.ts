import { Schema, type Node as DocNode } from 'prosemirror-model';
import type { ScriptBlockKind } from '$lib/scriptTypes.js';

/**
 * The script as one document: scenes from the timeline, each holding elements.
 * A scene without text still has one empty line, so there is always somewhere
 * to write. `key` identifies a line on screen; saved identity, authorship and
 * locks are looked up by key and never live in the document.
 */
export const schema = new Schema({
  nodes: {
    doc: { content: 'scene+' },
    scene: {
      content: 'line+',
      // Joining and lifting stop at a scene. Scenes belong to the timeline.
      isolating: true,
      selectable: false,
      attrs: { nodeId: { default: '' } },
      toDOM: (node) => ['section', { 'data-scene': String(node.attrs.nodeId) }, 0],
    },
    line: {
      content: 'text*',
      marks: '',
      whitespace: 'pre',
      selectable: false,
      attrs: { kind: { default: 'action' }, key: { default: null } },
      toDOM: (node) => ['p', { class: `line ${String(node.attrs.kind)}` }, 0],
      parseDOM: [{ tag: 'p' }],
    },
    text: {},
  },
});

export interface Line {
  key: string;
  kind: ScriptBlockKind;
  text: string;
}

let nextKey = 0;
export function createLineKey(): string {
  nextKey += 1;
  return `line-${nextKey}`;
}

export function lineNode(line: { key?: string; kind: ScriptBlockKind; text: string }): DocNode {
  return schema.nodes.line.create(
    { kind: line.kind, key: line.key ?? createLineKey() },
    line.text ? schema.text(line.text) : null,
  );
}

export function sceneNode(nodeId: string, lines: Line[]): DocNode {
  const content = lines.length > 0 ? lines.map(lineNode) : [lineNode({ kind: 'action', text: '' })];
  return schema.nodes.scene.create({ nodeId }, content);
}

export function linesOf(scene: DocNode): Line[] {
  const lines: Line[] = [];
  scene.forEach((node) => {
    lines.push({
      key: String(node.attrs.key),
      kind: node.attrs.kind as ScriptBlockKind,
      text: node.textContent,
    });
  });
  return lines;
}

export interface ScenePosition {
  nodeId: string;
  node: DocNode;
  /** Position before the scene node. */
  pos: number;
  index: number;
}

export function scenesOf(doc: DocNode): ScenePosition[] {
  const scenes: ScenePosition[] = [];
  doc.forEach((node, pos, index) => {
    scenes.push({ nodeId: String(node.attrs.nodeId), node, pos, index });
  });
  return scenes;
}

export function findScene(doc: DocNode, nodeId: string): ScenePosition | undefined {
  return scenesOf(doc).find((scene) => scene.nodeId === nodeId);
}

export function findLine(doc: DocNode, key: string): { node: DocNode; pos: number } | undefined {
  let found: { node: DocNode; pos: number } | undefined;
  doc.descendants((node, pos) => {
    if (found) return false;
    if (node.type === schema.nodes.line && node.attrs.key === key) found = { node, pos };
    return node.type === schema.nodes.scene;
  });
  return found;
}
