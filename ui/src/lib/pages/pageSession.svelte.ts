import { workspaceLayout } from '$lib/stores/workspaceLayout.svelte.js';
import { baseKeymap, chainCommands, joinBackward, joinForward } from 'prosemirror-commands';
import { history, redo, redoDepth, undo, undoDepth } from 'prosemirror-history';
import { keymap } from 'prosemirror-keymap';
import type { Node as DocNode } from 'prosemirror-model';
import { EditorState, Plugin, TextSelection, type Transaction } from 'prosemirror-state';
import { ReplaceStep } from 'prosemirror-transform';
import { EditorView } from 'prosemirror-view';
import { layoutScript, readScriptBlocks } from '$lib/api.js';
import { createCommandId } from '$lib/commandTransport.js';
import { editorState } from '$lib/stores/editor.svelte.js';
import { notify } from '$lib/stores/notifications.svelte.js';
import {
  MAIN_SCRIPT_DOCUMENT_ID,
  applySceneRevision,
  applySceneStart,
  getCachedScriptDocumentProjection,
  refreshScriptDocumentProjection,
} from '$lib/stores/scriptDocumentProjection.svelte.js';
import { getCachedTimelineRenderProjection } from '$lib/stores/timelineRenderProjection.svelte.js';
import type {
  ScriptBlockKind,
  ScriptBlockProjection,
  ScriptDocumentProjection,
  ScriptElement,
} from '$lib/scriptTypes.js';
import {
  backspaceElement,
  caretOf,
  deleteSelection,
  deleteWithinScenes,
  divideScene,
  enter,
  forwardDelete,
  headingAsTyped,
  isUnwritten,
  lineBreak,
  nextUnwrittenScene,
  selectSceneEnd,
  setElement,
  tab,
} from './commands.js';
import {
  breakPlaces,
  decoratePages,
  pageAt,
  type PageLayout,
  type PageMarks,
} from './decorations.js';
import { findMatches, replaceMatches, type Match } from './find.js';
import {
  findScene,
  lineNode,
  linesOf,
  scenesOf,
  schema,
  sceneNode,
  createLineKey,
  type Line,
} from './schema.js';
import { linesOfPassage } from './passages.js';
import { SceneSaves, blocksOf, isGenerated, type SaveStatus } from './sceneSaves.js';
import { sceneOrder, scriptScenes, type ScriptSceneClip } from './scriptScenes.js';
import { suggestionsFor, type Suggestions } from './suggestions.js';

const SAVE_DELAY_MS = 1200;
const REFRESH_DELAY_MS = 200;
const LAYOUT_DELAY_MS = 400;

export interface SceneSummary {
  nodeId: string;
  /** The heading as written, or the clip's name before there is one. */
  title: string;
  written: boolean;
  page: number;
  hasWriterText: boolean;
  hasAiText: boolean;
}

export interface SceneProblem {
  nodeId: string;
  title: string;
  /** The saved text, when it differs from this draft. */
  saved: string | null;
  removed: boolean;
  error: string | null;
}

interface PagesState {
  ready: boolean;
  sceneId: string | null;
  element: ScriptBlockKind | null;
  page: number;
  pageCount: number;
  status: SaveStatus;
  scenes: SceneSummary[];
  problems: SceneProblem[];
  canUndo: boolean;
  canRedo: boolean;
  find: { open: boolean; query: string; count: number; current: number };
  suggestions: (Suggestions & { selected: number; left: number; top: number }) | null;
}

function emptyState(): PagesState {
  return {
    ready: false,
    sceneId: null,
    element: null,
    page: 1,
    pageCount: 1,
    status: 'saved',
    scenes: [],
    problems: [],
    canUndo: false,
    canRedo: false,
    find: { open: false, query: '', count: 0, current: -1 },
    suggestions: null,
  };
}

/** What the page panel and the scene list show. Written only by this module. */
export const pages = $state<PagesState>(emptyState());

const TRUSTED = 'fromSavedScript';
const REFRESH = 'refresh';

/** Names the story bible knows, for completing cues and headings. */
let knownNames: { characters: string[]; locations: string[] } = { characters: [], locations: [] };

let scenesToCheck: ReadonlySet<string> = new Set();

let session: PageSession | null = null;

/**
 * One open script: the document on screen, its unsaved changes and its undo
 * history. It outlives the page panel, so changing workspace loses nothing.
 */
class PageSession {
  state: EditorState | null = null;
  view: EditorView | null = null;
  readonly saves: SceneSaves;
  private clips: ScriptSceneClip[] = [];
  /** The clip last selected because the caret was in it. */
  private followed: string | null = null;
  /** Clips the timeline has reported. A new scene is saved a moment before that. */
  private readonly arrived = new Set<string>();
  /** Clips deleted from the timeline while they still had unsaved text. */
  private removed = new Set<string>();
  private readonly passages = new Map<string, ScriptElement[]>();
  private layout: PageLayout | null = null;
  private matches: Match[] = [];
  private saveTimer: ReturnType<typeof setTimeout> | null = null;
  private refreshTimer: ReturnType<typeof setTimeout> | null = null;
  private layoutTimer: ReturnType<typeof setTimeout> | null = null;
  private layoutRequest = 0;
  private syncing = false;
  private syncAgain = false;
  private closed = false;

  constructor() {
    const io = {
      documentId: MAIN_SCRIPT_DOCUMENT_ID,
      lines: (nodeId: string) => {
        const scene = this.state && findScene(this.state.doc, nodeId);
        return scene ? linesOf(scene.node) : null;
      },
      createCommandId,
      revise: async (...args: Parameters<typeof applySceneRevision>) =>
        (await applySceneRevision(...args)).projection.payload,
      start: async (...args: Parameters<typeof applySceneStart>) =>
        (await applySceneStart(...args)).projection.payload,
      refresh: async () =>
        (await refreshScriptDocumentProjection({ document_id: MAIN_SCRIPT_DOCUMENT_ID })).payload,
      changed: () => this.scheduleRefresh(),
      settled: () => void this.sync(),
    };
    this.saves = new SceneSaves(io);
  }

  // --- Saved script to screen ---

  async sync(): Promise<void> {
    if (this.syncing) {
      this.syncAgain = true;
      return;
    }
    this.syncing = true;
    try {
      do {
        this.syncAgain = false;
        const script = savedScript();
        const timeline = getCachedTimelineRenderProjection()?.payload;
        if (!script || !timeline) return;
        await this.readPassages(script);
        if (this.closed) return;
        if (script !== savedScript()) this.syncAgain = true;
        else this.show(scriptScenes(timeline.clips, script), script);
      } while (this.syncAgain);
    } catch (error) {
      if (!this.closed) {
        notify('error', error instanceof Error ? error.message : 'The script could not be shown.');
      }
    } finally {
      this.syncing = false;
    }
  }

  /** The backend decides where the elements of an AI passage begin and end. */
  private async readPassages(script: ScriptDocumentProjection): Promise<void> {
    const wanted = script.segments
      .flatMap((segment) => segment.blocks)
      .filter((block) => isPassage(block) && !this.passages.has(passageId(block)));
    if (wanted.length === 0) return;
    const read = await readScriptBlocks(
      wanted.map((block) => ({
        kind: block.block.block_kind,
        text: block.block.text,
        generated: isGenerated(block),
      })),
    );
    wanted.forEach((block, index) => this.passages.set(passageId(block), read[index] ?? []));
  }

  private elementsOf(block: ScriptBlockProjection): ScriptElement[] {
    const { block_kind: kind, text } = block.block;
    if (!isPassage(block)) return [{ kind, text }];
    return linesOfPassage(text, this.passages.get(passageId(block)) ?? [], isGenerated(block));
  }

  private show(clips: ScriptSceneClip[], script: ScriptDocumentProjection): void {
    this.clips = clips;
    const old = this.state;
    const onScreen = new Map(
      old ? scenesOf(old.doc).map((scene) => [scene.nodeId, scene.node] as const) : [],
    );
    const reload = new Set(this.saves.reconcile(script));
    const load: { nodeId: string; blocks: ScriptBlockProjection[]; keys: string[][] }[] = [];

    const nodeFor = (nodeId: string): DocNode => {
      const current = onScreen.get(nodeId);
      if (current && !reload.has(nodeId)) return current;
      const blocks = blocksOf(script, nodeId);
      const elements = blocks.map((block) => this.elementsOf(block));
      const lines = keepKeys(current ? linesOf(current) : [], elements.flat());
      let at = 0;
      const keys = elements.map((items) =>
        lines.slice(at, (at += items.length)).map((line) => line.key),
      );
      load.push({ nodeId, blocks, keys });
      return sceneNode(nodeId, lines);
    };

    const { order, removed, gone } = sceneOrder(
      clips.map((clip) => clip.nodeId),
      [...onScreen.keys()],
      (nodeId) => this.arrived.has(nodeId),
      (nodeId) => this.saves.isDirty(nodeId),
    );
    for (const { nodeId } of clips) this.arrived.add(nodeId);
    gone.forEach((nodeId) => this.saves.forget(nodeId));
    this.removed = new Set(removed);
    if (order.length === 0) return;

    const doc = schema.nodes.doc.create(null, order.map(nodeFor));
    if (!old) {
      this.state = EditorState.create({ doc, plugins: this.plugins() });
    } else if (!old.doc.eq(doc)) {
      this.dispatch(replaceDocument(old, doc));
      this.hideOldCaret();
    }
    for (const { nodeId, blocks, keys } of load) this.saves.load(nodeId, blocks, keys);
    pages.ready = true;
    this.view?.updateState(this.state as EditorState);
    this.refresh();
    this.scheduleLayout();
  }

  /** Without the focus, the browser would draw its caret where the old text was. */
  private hideOldCaret(): void {
    if (!this.view || this.view.hasFocus()) return;
    const selection = this.view.dom.ownerDocument.getSelection();
    if (selection?.anchorNode && this.view.dom.contains(selection.anchorNode)) {
      selection.removeAllRanges();
    }
  }

  // --- Editing ---

  private plugins(): Plugin[] {
    return [
      history({ newGroupDelay: 700 }),
      new Plugin({
        filterTransaction: (tr, state) => this.allows(tr, state),
        appendTransaction: (transactions, _, state) => {
          const typed = transactions.some(
            (tr) =>
              tr.docChanged &&
              !tr.getMeta(TRUSTED) &&
              !tr.getMeta('history$') &&
              tr.steps.every((step) => step instanceof ReplaceStep),
          );
          return typed ? headingAsTyped(state.tr) : null;
        },
      }),
      new Plugin({
        key: decoratePages.key,
        state: {
          init: () => decoratePages.empty,
          apply: (tr, set, _, state) =>
            tr.getMeta(REFRESH)
              ? decoratePages.build(state.doc, this.marks())
              : set.map(tr.mapping, tr.doc),
        },
        props: { decorations: (state) => decoratePages.key.getState(state) },
      }),
      keymap(this.keys()),
      keymap(baseKeymap),
    ];
  }

  private keys(): Record<string, import('prosemirror-state').Command> {
    const kinds: ScriptBlockKind[] = [
      'scene_heading',
      'action',
      'character',
      'parenthetical',
      'dialogue',
      'transition',
      'shot',
      'note',
    ];
    return {
      ArrowDown: () => this.moveSuggestion(1),
      ArrowUp: () => this.moveSuggestion(-1),
      // ProseMirror marks every Escape as handled, so the page leaves focus mode itself.
      Escape: () => {
        if (!this.closeSuggestions()) workspaceLayout.focus = false;
        return true;
      },
      Enter: (state, dispatch, view) => {
        if (this.acceptSuggestion()) return true;
        const caret = caretOf(state);
        const heading = caret?.kind === 'scene_heading' && caret.line.textContent.trim() !== '';
        if (caret && heading && caret.index > 0 && caret.offset === caret.line.content.size) {
          this.startSceneAt(caret.scene.nodeId, caret.index);
        }
        return this.state ? enter(this.state, dispatch, view) : false;
      },
      'Shift-Enter': lineBreak(),
      Tab: (state, dispatch, view) =>
        this.acceptSuggestion() || tab(1)(state, dispatch, view) || true,
      'Shift-Tab': (state, dispatch, view) => tab(-1)(state, dispatch, view) || true,
      Backspace: chainCommands(
        deleteSelection,
        (state) => this.dropEmptyScene(state),
        backspaceElement,
        joinBackward,
      ),
      Delete: chainCommands(deleteSelection, forwardDelete, joinForward),
      'Mod-z': undo,
      'Mod-y': redo,
      'Shift-Mod-z': redo,
      'Mod-Enter': () => this.newScene(),
      'Mod-ArrowDown': () => this.stepScene(1),
      'Mod-ArrowUp': () => this.stepScene(-1),
      'Mod-j': nextUnwrittenScene,
      ...Object.fromEntries(kinds.map((kind, index) => [`Mod-${index + 1}`, setElement(kind)])),
    };
  }

  /**
   * Scenes are added, removed and ordered by the timeline, locked text stays as
   * it is, and a scene being generated is not edited under the model.
   */
  private allows(tr: Transaction, state: EditorState): boolean {
    if (!tr.docChanged || tr.getMeta(TRUSTED)) return true;
    if (tr.doc.childCount !== state.doc.childCount) return false;
    for (let index = 0; index < tr.doc.childCount; index += 1) {
      const before = state.doc.child(index);
      const after = tr.doc.child(index);
      if (before === after) continue;
      const nodeId = String(before.attrs.nodeId);
      if (after.attrs.nodeId !== nodeId) return false;
      if (editorState.streamingNodeId === nodeId) return false;
      const held = this.saves.records.get(nodeId)?.held ?? [];
      if (held.length === 0) continue;
      const old = linesOf(before);
      const lines = linesOf(after);
      for (const { keys } of held) {
        const at = lines.findIndex((line) => line.key === keys[0]);
        const was = old.findIndex((line) => line.key === keys[0]);
        const intact = keys.every(
          (key, offset) =>
            lines[at + offset]?.key === key &&
            lines[at + offset]?.text === old[was + offset]?.text &&
            lines[at + offset]?.kind === old[was + offset]?.kind,
        );
        if (at < 0 || !intact) return false;
      }
    }
    return true;
  }

  dispatch(tr: Transaction): void {
    const before = this.state;
    if (!before) return;
    this.state = before.apply(tr);
    this.view?.updateState(this.state);
    const changed = this.state.doc !== before.doc;
    if (changed && !tr.getMeta(TRUSTED)) {
      this.state.doc.forEach((scene, _, index) => {
        if (scene !== before.doc.maybeChild(index)) this.saves.edited(String(scene.attrs.nodeId));
      });
      this.scheduleSave();
      this.scheduleLayout();
    }
    if (!tr.getMeta(REFRESH)) {
      this.scheduleRefresh();
      this.suggest(changed && !tr.getMeta(TRUSTED));
    }
  }

  newScene(): boolean {
    const caret = this.state && caretOf(this.state);
    if (!caret) return false;
    // One empty new scene is enough.
    const unborn = this.saves.records.get(caret.scene.nodeId)?.bornFrom !== null;
    if (unborn && isUnwritten(caret.scene.node)) return true;
    this.startSceneAt(caret.scene.nodeId, caret.scene.node.childCount);
    return true;
  }

  private startSceneAt(nodeId: string, line: number): boolean {
    const scene = this.state && findScene(this.state.doc, nodeId);
    if (!this.state || !scene) return false;
    const held = this.saves.records.get(nodeId)?.held ?? [];
    const moved = new Set(
      linesOf(scene.node)
        .slice(line)
        .map((item) => item.key),
    );
    if (held.some(({ keys }) => keys.some((key) => moved.has(key)))) {
      notify('warning', 'Locked text cannot move into a new scene. Unlock it first.');
      return false;
    }
    if (editorState.streamingNodeId === nodeId) return false;
    const newNodeId = crypto.randomUUID();
    const tr = divideScene(this.state.tr, nodeId, line, newNodeId);
    if (!tr) return false;
    this.saves.addUnborn(newNodeId, nodeId);
    // Undo steps back through the words. The scene itself is a timeline clip.
    this.dispatch(tr.setMeta(TRUSTED, true).setMeta('addToHistory', false).scrollIntoView());
    this.scheduleSave();
    this.scheduleLayout();
    this.refresh();
    return true;
  }

  /** Backspace takes back a new scene that has nothing in it. */
  private dropEmptyScene(state: EditorState): boolean {
    const caret = caretOf(state);
    if (!caret || !state.selection.empty || caret.offset !== 0 || caret.index !== 0) return false;
    const { nodeId, node, pos } = caret.scene;
    const record = this.saves.records.get(nodeId);
    if (!record || record.bornFrom === null || record.attempt || !isUnwritten(node)) return false;
    this.saves.forget(nodeId);
    const tr = state.tr.delete(pos, pos + node.nodeSize);
    tr.setSelection(TextSelection.near(tr.doc.resolve(Math.max(pos - 1, 0)), -1));
    this.dispatch(tr.setMeta(TRUSTED, true).setMeta('addToHistory', false).scrollIntoView());
    this.refresh();
    return true;
  }

  // --- Clipboard ---

  readonly handlePaste = (_: EditorView, event: ClipboardEvent): boolean => {
    const text = event.clipboardData?.getData('text/plain').replace(/\r\n?/g, '\n') ?? '';
    if (!text || !this.state) return true;
    if (!text.trim().includes('\n')) {
      const tr = this.state.tr;
      if (!tr.selection.empty) deleteWithinScenes(tr);
      this.dispatch(tr.insertText(text.trim() === '' ? ' ' : text.replace(/\n/g, '')));
      return true;
    }
    void this.pastePassage(text);
    return true;
  };

  private async pastePassage(text: string): Promise<void> {
    let elements: ScriptElement[] | undefined;
    try {
      [elements] = await readScriptBlocks([{ kind: 'action', text, generated: true }]);
    } catch (error) {
      notify('error', error instanceof Error ? error.message : 'The text could not be pasted.');
      return;
    }
    if (this.closed || !this.state || !elements?.length) return;
    const tr = this.state.tr;
    if (!tr.selection.empty) deleteWithinScenes(tr);
    const caret = tr.selection.$head;
    if (caret.depth < 2) return;
    const lines = elements.map((element) => lineNode(element));
    let pos = caret.before(2);
    if (caret.parent.content.size === 0) tr.delete(pos, pos + caret.parent.nodeSize);
    else if (caret.parentOffset === caret.parent.content.size) pos = caret.after(2);
    else if (caret.parentOffset > 0) {
      const attrs = { kind: caret.parent.attrs.kind as string, key: createLineKey() };
      tr.split(caret.pos, 1, [{ type: schema.nodes.line, attrs }]);
      pos = tr.mapping.map(pos) + caret.parentOffset + 2;
    }
    tr.insert(pos, lines);
    const end = pos + lines.reduce((size, line) => size + line.nodeSize, 0);
    tr.setSelection(TextSelection.create(tr.doc, end - 1));
    this.dispatch(tr.setMeta('paste', true).scrollIntoView());
    this.divideAtHeadings(lines.map((line) => String(line.attrs.key)));
  }

  /** Each pasted heading after the first line of a scene starts its own scene. */
  private divideAtHeadings(keys: string[]): void {
    for (const key of keys) {
      const place = this.state && placeOf(this.state.doc, key);
      if (place?.kind === 'scene_heading' && place.index > 0) {
        this.startSceneAt(place.nodeId, place.index);
      }
    }
  }

  readonly handleCut = (view: EditorView, event: ClipboardEvent): boolean => {
    if (view.state.selection.empty) return false;
    const text = plainText(view.state.selection.content().content);
    event.clipboardData?.setData('text/plain', text);
    event.preventDefault();
    return deleteSelection(view.state, (tr) => this.dispatch(tr));
  };

  readonly handleTextInput = (view: EditorView, _: number, __: number, text: string): boolean => {
    const { selection } = view.state;
    if (selection.$from.sameParent(selection.$to)) return false;
    const tr = view.state.tr;
    deleteWithinScenes(tr);
    this.dispatch(tr.insertText(text).scrollIntoView());
    return true;
  };

  // --- Completion ---

  private suggest(typed: boolean): void {
    if (!typed || !this.view?.hasFocus() || !this.state?.selection.empty) {
      if (pages.suggestions) pages.suggestions = null;
      return;
    }
    const caret = caretOf(this.state);
    const found = caret && suggestionsFor(caret, this.state.doc, knownNames);
    if (!found) {
      pages.suggestions = null;
      return;
    }
    const at = this.view.coordsAtPos(this.state.selection.head - found.typed.length);
    pages.suggestions = { ...found, selected: 0, left: at.left, top: at.bottom };
  }

  private moveSuggestion(step: 1 | -1): boolean {
    const open = pages.suggestions;
    if (!open) return false;
    open.selected = (open.selected + step + open.options.length) % open.options.length;
    return true;
  }

  closeSuggestions(): boolean {
    if (!pages.suggestions) return false;
    pages.suggestions = null;
    return true;
  }

  acceptSuggestion(index = pages.suggestions?.selected ?? 0): boolean {
    const open = pages.suggestions;
    const option = open?.options[index];
    if (!open || option === undefined || !this.state) return false;
    pages.suggestions = null;
    const { head } = this.state.selection;
    this.dispatch(this.state.tr.insertText(option, head - open.typed.length, head));
    pages.suggestions = null;
    return true;
  }

  // --- Finding ---

  setFind(open: boolean, query = pages.find.query): void {
    pages.find.open = open;
    pages.find.query = query;
    this.updateMatches();
    if (open && this.matches.length > 0) {
      const from = this.state?.selection.from ?? 0;
      const next = this.matches.findIndex((match) => match.to >= from);
      pages.find.current = Math.max(next, 0);
    }
    this.refresh();
    if (open) this.showMatch();
  }

  stepFind(step: 1 | -1): void {
    if (this.matches.length === 0) return;
    pages.find.current = (pages.find.current + step + this.matches.length) % this.matches.length;
    this.showMatch();
    this.refresh();
  }

  replace(text: string, all: boolean): void {
    if (!this.state) return;
    this.updateMatches();
    const chosen = all ? this.matches : this.matches.slice(pages.find.current).slice(0, 1);
    const editable = chosen.filter(({ key }) => !this.isLocked(key));
    if (editable.length > 0) {
      this.dispatch(replaceMatches(this.state.tr, editable, text));
    }
    if (editable.length < chosen.length) {
      notify('info', 'Locked text was left as it is.');
    }
    this.updateMatches();
    this.refresh();
    this.showMatch();
  }

  private isLocked(key: string): boolean {
    return [...this.saves.records.values()].some((record) => record.info.get(key)?.locked);
  }

  private updateMatches(): void {
    const { open, query } = pages.find;
    this.matches = open && this.state ? findMatches(this.state.doc, query) : [];
    pages.find.count = this.matches.length;
    pages.find.current = Math.min(Math.max(pages.find.current, 0), this.matches.length - 1);
  }

  private showMatch(): void {
    const match = this.matches[pages.find.current];
    if (!match || !this.state) return;
    const selection = TextSelection.create(this.state.doc, match.from, match.to);
    this.dispatch(this.state.tr.setSelection(selection).scrollIntoView());
  }

  // --- Marks and summaries ---

  private marks(): PageMarks {
    const streaming = editorState.streamingNodeId;
    return {
      names: new Map(this.clips.map((clip) => [clip.nodeId, clip.name])),
      info: (nodeId, key) => this.saves.records.get(nodeId)?.info.get(key),
      layout: this.layout,
      find: { matches: this.matches, current: pages.find.current },
      generating: streaming ? { nodeId: streaming, text: editorState.streamingText } : null,
      toCheck: scenesToCheck,
    };
  }

  scheduleRefresh(): void {
    this.refreshTimer ??= setTimeout(() => this.refresh(), REFRESH_DELAY_MS);
  }

  refresh(): void {
    if (this.refreshTimer !== null) clearTimeout(this.refreshTimer);
    this.refreshTimer = null;
    if (!this.state || this.closed) return;
    if (pages.find.open) this.updateMatches();
    this.dispatch(this.state.tr.setMeta(REFRESH, true).setMeta('addToHistory', false));
    const { doc, selection } = this.state;
    const caret = caretOf(this.state);
    // Follow the caret until the writer picks a clip somewhere else.
    const follow =
      caret !== null &&
      (caret.scene.nodeId !== pages.sceneId || editorState.selectedNodeId === this.followed);
    pages.element = caret?.kind ?? null;
    pages.sceneId = caret?.scene.nodeId ?? null;
    const breaks = breakPlaces(doc, this.layout);
    pages.page = pageAt(breaks, selection.head);
    pages.pageCount = Math.max(this.layout?.result.page_count ?? 1, 1);
    pages.status = this.saves.status();
    pages.canUndo = undoDepth(this.state) > 0;
    pages.canRedo = redoDepth(this.state) > 0;
    const names = new Map(this.clips.map((clip) => [clip.nodeId, clip.name]));
    pages.scenes = scenesOf(doc).map(({ nodeId, node, pos }) => {
      const lines = linesOf(node).filter((line) => line.text.trim() !== '');
      const info = this.saves.records.get(nodeId)?.info;
      const isAi = (line: Line) =>
        line.text.split('\n').some((text) => info?.get(line.key)?.ai.has(text.trim()));
      return {
        nodeId,
        title:
          lines.find((line) => line.kind === 'scene_heading')?.text.toUpperCase() ??
          names.get(nodeId) ??
          'New scene',
        written: lines.length > 0,
        page: pageAt(breaks, pos + 2),
        hasAiText: lines.some(isAi),
        hasWriterText: lines.some((line) => !isAi(line)),
      };
    });
    pages.problems = pages.scenes.flatMap(({ nodeId, title }) => {
      const record = this.saves.records.get(nodeId);
      const removed = this.removed.has(nodeId);
      if (!record || (!record.conflict && !record.error && !removed)) return [];
      const saved = record.conflict?.map((block) => block.block.text).join('\n\n') ?? null;
      return [{ nodeId, title, saved, removed, error: record.error }];
    });
    if (follow && this.view?.hasFocus()) this.select(caret.scene.nodeId);
  }

  /** The timeline and the scene details follow the caret. */
  private select(nodeId: string): void {
    const clip = this.clips.find((item) => item.nodeId === nodeId);
    if (!clip) return;
    this.followed = nodeId;
    if (editorState.selectedNodeId === nodeId) return;
    editorState.selectedNodeId = nodeId;
    editorState.selectedLevel = clip.level;
  }

  focusCaretScene(): void {
    const caret = this.state && caretOf(this.state);
    if (caret) this.select(caret.scene.nodeId);
  }

  private stepScene(step: 1 | -1): boolean {
    if (!this.state) return false;
    const at = caretOf(this.state)?.scene.index ?? 0;
    const target = scenesOf(this.state.doc)[at + step];
    if (target) this.goTo(target.nodeId, true);
    return true;
  }

  goTo(nodeId: string, focus: boolean): void {
    const scene = this.state && findScene(this.state.doc, nodeId);
    if (!this.state || !scene) return;
    // Focus first: it scrolls to the caret, which is still in the scene being left.
    if (focus) this.view?.focus();
    const tr = this.state.tr;
    if (isUnwritten(scene.node)) selectSceneEnd(tr, scene);
    else tr.setSelection(TextSelection.create(tr.doc, scene.pos + 2));
    this.dispatch(tr);
    this.refresh();
    // A chosen scene goes to the top of the panel, not just into view.
    this.view?.dom
      .querySelector(`[data-scene="${CSS.escape(nodeId)}"]`)
      ?.scrollIntoView({ block: 'start' });
  }

  private scheduleLayout(): void {
    this.layoutTimer ??= setTimeout(() => void this.updateLayout(), LAYOUT_DELAY_MS);
  }

  private async updateLayout(): Promise<void> {
    this.layoutTimer = null;
    if (!this.state || this.closed) return;
    const lines = scenesOf(this.state.doc)
      .flatMap((scene) => linesOf(scene.node))
      .filter((line) => line.text.trim() !== '');
    const request = ++this.layoutRequest;
    try {
      const result = await layoutScript(lines.map(({ kind, text }) => ({ kind, text })));
      if (this.closed || request !== this.layoutRequest) return;
      this.layout = { result, keys: lines.map((line) => line.key) };
      this.refresh();
    } catch {
      // The pages on screen keep their last breaks and update with the next edit.
    }
  }

  // --- Saving ---

  private scheduleSave(): void {
    if (this.saveTimer !== null) clearTimeout(this.saveTimer);
    this.saveTimer = setTimeout(() => void this.save(), SAVE_DELAY_MS);
  }

  /** Save now. True when nothing is left unsaved. */
  async save(): Promise<boolean> {
    if (this.saveTimer !== null) clearTimeout(this.saveTimer);
    this.saveTimer = null;
    await this.saves.flush();
    // Words typed while a save was running are part of this request too.
    if (this.saves.status() === 'unsaved') await this.saves.flush();
    this.refresh();
    return this.saves.status() === 'saved';
  }

  async keepMine(nodeId: string): Promise<void> {
    await this.saves.keepMine(nodeId);
    this.refresh();
  }

  async retry(nodeId: string): Promise<void> {
    this.saves.edited(nodeId);
    await this.save();
  }

  /** Replace this draft with what is saved. */
  useSaved(nodeId: string): void {
    const script = savedScript();
    const scene = this.state && findScene(this.state.doc, nodeId);
    if (!script || !scene || !this.state) return;
    if (this.removed.has(nodeId)) {
      this.saves.forget(nodeId);
      this.removed.delete(nodeId);
      const tr = this.state.tr;
      if (this.state.doc.childCount > 1) tr.delete(scene.pos, scene.pos + scene.node.nodeSize);
      this.dispatch(tr.setMeta(TRUSTED, true).setMeta('addToHistory', false));
      this.refresh();
      return;
    }
    // Forget what was typed, so that the next comparison loads the saved text.
    this.saves.load(nodeId, [], []);
    void this.sync();
  }

  close(): void {
    this.closed = true;
    this.saves.close();
    for (const timer of [this.saveTimer, this.refreshTimer, this.layoutTimer]) {
      if (timer !== null) clearTimeout(timer);
    }
    this.view?.destroy();
    this.view = null;
  }
}

function savedScript(): ScriptDocumentProjection | undefined {
  return getCachedScriptDocumentProjection({ document_id: MAIN_SCRIPT_DOCUMENT_ID })?.payload;
}

/** Only action blocks can hold several elements. */
function isPassage(block: ScriptBlockProjection): boolean {
  return (
    block.block.block_kind === 'action' && (isGenerated(block) || block.block.text.includes('\n'))
  );
}

function passageId(block: ScriptBlockProjection): string {
  return `${block.block.id} ${block.revision_event_id ?? ''}`;
}

/** Lines that did not change keep their identity, so the caret stays put. */
function keepKeys(old: Line[], elements: ScriptElement[]): Line[] {
  const kept = (line: Line | undefined, element: ScriptElement | undefined) =>
    line && element && line.kind === element.kind && line.text === element.text ? line : null;
  const lines: (Line | null)[] = elements.map(() => null);
  let start = 0;
  for (; start < elements.length; start += 1) {
    const line = kept(old[start], elements[start]);
    if (!line) break;
    lines[start] = line;
  }
  for (let end = 1; end <= Math.min(elements.length, old.length) - start; end += 1) {
    const line = kept(old[old.length - end], elements[elements.length - end]);
    if (!line) break;
    lines[elements.length - end] = line;
  }
  return elements.map((element, index) => lines[index] ?? { key: createLineKey(), ...element });
}

/** The smallest replacement that turns one document into the other. */
function replaceDocument(state: EditorState, doc: DocNode): Transaction {
  const tr = state.tr.setMeta(TRUSTED, true).setMeta('addToHistory', false);
  const start = state.doc.content.findDiffStart(doc.content);
  if (start === null) return tr;
  let end = state.doc.content.findDiffEnd(doc.content);
  if (!end) return tr;
  // Whole lines and scenes, never part of a line.
  const startAt = state.doc.resolve(start);
  const from = startAt.depth === 0 ? start : startAt.before(startAt.depth >= 2 ? 2 : 1);
  const overlap = Math.max(start - Math.min(end.a, end.b), 0);
  end = { a: end.a + overlap, b: end.b + overlap };
  const whole = (at: DocNode, pos: number) => {
    const place = at.resolve(pos);
    return place.depth === 0 ? pos : place.after(1);
  };
  const top = startAt.depth === 0 ? from : startAt.before(1);
  const caret = caretOf(state);
  tr.replaceWith(top, whole(state.doc, end.a), doc.slice(top, whole(doc, end.b)).content);
  const line = caret && placeOf(tr.doc, String(caret.line.attrs.key));
  if (line) {
    const pos = line.pos + 1 + Math.min(caret.offset, line.size);
    tr.setSelection(TextSelection.create(tr.doc, pos));
  } else {
    // The caret's line was replaced, so stay in its scene and not in the next one.
    const scene = caret && findScene(tr.doc, caret.scene.nodeId);
    if (scene) tr.setSelection(TextSelection.create(tr.doc, scene.pos + 2));
  }
  return tr;
}

function placeOf(
  doc: DocNode,
  key: string,
): { nodeId: string; index: number; kind: string; pos: number; size: number } | null {
  for (const scene of scenesOf(doc)) {
    let pos = scene.pos + 1;
    for (let index = 0; index < scene.node.childCount; index += 1) {
      const line = scene.node.child(index);
      if (line.attrs.key === key) {
        const kind = String(line.attrs.kind);
        return { nodeId: scene.nodeId, index, kind, pos, size: line.content.size };
      }
      pos += line.nodeSize;
    }
  }
  return null;
}

/** Copied text reads as a screenplay in any other program. */
export function plainText(content: import('prosemirror-model').Fragment): string {
  const parts: string[] = [];
  content.descendants((node) => {
    if (node.isText || node.type === schema.nodes.scene) return true;
    const kind = node.attrs.kind as ScriptBlockKind;
    const upper = ['scene_heading', 'character', 'transition', 'shot'].includes(kind);
    const text = upper ? node.textContent.toUpperCase() : node.textContent;
    const speech = kind === 'dialogue' || kind === 'parenthetical';
    parts.push(parts.length === 0 ? '' : speech ? '\n' : '\n\n');
    parts.push(kind === 'parenthetical' && !text.startsWith('(') ? `(${text})` : text);
    return false;
  });
  return parts.length > 0 ? parts.join('') : content.textBetween(0, content.size, '\n');
}

// --- What the interface calls ---

/** Show the saved script and timeline as they are now. */
export function syncPages(): void {
  session ??= new PageSession();
  void session.sync();
}

export function setKnownNames(names: { characters: string[]; locations: string[] }): void {
  knownNames = names;
}

export function setScenesToCheck(scenes: ReadonlySet<string>): void {
  scenesToCheck = scenes;
  session?.scheduleRefresh();
}

export function refreshPageMarks(): void {
  session?.scheduleRefresh();
}

/** Attach the open script to the page panel. Returns its cleanup. */
export function mountPages(element: HTMLElement): () => void {
  const owner = session;
  if (!owner?.state) return () => {};
  const view = new EditorView(element, {
    state: owner.state,
    dispatchTransaction: (tr) => owner.dispatch(tr),
    handlePaste: owner.handlePaste,
    handleDrop: () => true,
    handleTextInput: owner.handleTextInput,
    handleDOMEvents: {
      cut: owner.handleCut,
      focus: () => {
        owner.focusCaretScene();
        return false;
      },
      blur: () => {
        owner.closeSuggestions();
        void owner.save();
        return false;
      },
    },
    clipboardTextSerializer: (slice) => plainText(slice.content),
    attributes: {
      'aria-label': 'Screenplay',
      'aria-multiline': 'true',
      role: 'textbox',
      spellcheck: 'true',
    },
    scrollMargin: { top: 80, bottom: 120, left: 0, right: 0 },
    scrollThreshold: { top: 40, bottom: 80, left: 0, right: 0 },
  });
  owner.view = view;
  owner.refresh();
  // Coming back from another workspace, show the caret once the page is laid out.
  requestAnimationFrame(() => {
    if (owner.view === view) view.dispatch(view.state.tr.scrollIntoView());
  });
  return () => {
    if (owner.view === view) owner.view = null;
    void owner.save();
    view.destroy();
  };
}

/** Save now. False when some text could not be saved. */
export async function savePages(): Promise<boolean> {
  return session ? session.save() : true;
}

/** End this script. Text that was not saved is gone, so save first. */
export function closePages(): void {
  session?.close();
  session = null;
  Object.assign(pages, emptyState());
}

function run(command: import('prosemirror-state').Command): void {
  const { state, view } = session ?? {};
  if (!state || !view) return;
  view.focus();
  command(state, (tr) => session?.dispatch(tr));
}

export const pageActions = {
  focus: () => session?.view?.focus(),
  setElement: (kind: ScriptBlockKind) => run(setElement(kind)),
  undo: () => run(undo),
  redo: () => run(redo),
  newScene: () => {
    session?.newScene();
    session?.view?.focus();
  },
  nextUnwritten: () => run(nextUnwrittenScene),
  goTo: (nodeId: string, focus = true) => session?.goTo(nodeId, focus),
  openFind: () => session?.setFind(true),
  closeFind: () => {
    session?.setFind(false);
    session?.view?.focus();
  },
  setQuery: (query: string) => session?.setFind(true, query),
  stepFind: (step: 1 | -1) => session?.stepFind(step),
  replace: (text: string, all: boolean) => session?.replace(text, all),
  acceptSuggestion: (index: number) => {
    session?.acceptSuggestion(index);
    session?.view?.focus();
  },
  keepMine: (nodeId: string) => session?.keepMine(nodeId),
  useSaved: (nodeId: string) => session?.useSaved(nodeId),
  retry: (nodeId: string) => session?.retry(nodeId),
};
