import type {
  ReviseSceneCommand,
  SceneBlockDraft,
  SceneBlockRef,
  ScriptBlockProjection,
  ScriptDocumentProjection,
  StartSceneCommand,
} from '$lib/scriptTypes.js';
import type { Line } from './schema.js';

/** What the backend knows about a line on screen. */
export interface LineInfo {
  blockId: string;
  /** Lines of text recorded as AI writing, trimmed. */
  ai: Set<string>;
  locked: boolean;
}

/** A locked block shown as several lines. It is always sent back whole. */
interface HeldBlock {
  keys: string[];
  draft: SceneBlockDraft;
}

interface Drafts {
  drafts: SceneBlockDraft[];
  /** Keys of the lines that make up each draft. */
  keys: string[][];
}

interface Attempt {
  commandId: string;
  sent: Drafts;
  request:
    | { kind: 'revise'; payload: ReviseSceneCommand }
    | { kind: 'start'; payload: StartSceneCommand; started: Drafts };
}

export interface SceneRecord {
  refs: SceneBlockRef[];
  /** Signature of the text the backend holds. Different text is unsaved. */
  baseline: string;
  info: Map<string, LineInfo>;
  held: HeldBlock[];
  /** Set until the new clip has been saved. */
  bornFrom: string | null;
  /** Saved text that differs from both this draft and what it was based on. */
  conflict: ScriptBlockProjection[] | null;
  error: string | null;
  /** A save whose result is unknown. It is repeated unchanged before others. */
  attempt: Attempt | null;
}

export interface SceneSavesIo {
  documentId: string;
  lines(nodeId: string): Line[] | null;
  createCommandId(): string;
  revise(payload: ReviseSceneCommand, commandId: string): Promise<ScriptDocumentProjection>;
  start(payload: StartSceneCommand, commandId: string): Promise<ScriptDocumentProjection>;
  /** Read the saved script again, after a save was refused. */
  refresh(): Promise<ScriptDocumentProjection>;
  /** Record or status changed. */
  changed(): void;
  /** Saving stopped, so the saved script can be compared again. */
  settled(): void;
}

export type SaveStatus = 'saved' | 'unsaved' | 'saving' | 'failed' | 'conflict';

const RETRY_MS = [2000, 5000, 15000];

/** A refusal is final. Any other failure may have been saved, so it is retried. */
function isRefusal(error: unknown): boolean {
  const cause = error instanceof Error ? error.cause : null;
  const kind = (cause as { kind?: unknown } | null | undefined)?.kind;
  return kind === 'conflict' || kind === 'bad_request' || kind === 'not_found';
}

function message(error: unknown): string {
  return error instanceof Error ? error.message : 'The screenplay could not be saved.';
}

/**
 * Saves scenes one at a time and in order. A draft leaves this object only when
 * the backend confirms it, or when the writer chooses the saved version.
 */
export class SceneSaves {
  readonly records = new Map<string, SceneRecord>();
  private running: Promise<void> | null = null;
  private retryTimer: ReturnType<typeof setTimeout> | null = null;
  private retries = 0;
  private closed = false;

  constructor(private readonly io: SceneSavesIo) {}

  get busy(): boolean {
    return this.running !== null;
  }

  /** Record what the backend holds for a scene whose lines were just loaded. */
  load(nodeId: string, blocks: ScriptBlockProjection[], keysByBlock: string[][]): void {
    const record = emptyRecord();
    record.refs = refsOf(blocks);
    blocks.forEach((block, index) => {
      const keys = keysByBlock[index] ?? [];
      remember(record, block, keys);
      if (block.locks.length > 0 && keys.length > 0) {
        const { id, block_kind, text } = block.block;
        record.held.push({ keys, draft: { block_id: id, block_kind, text } });
      }
    });
    this.records.set(nodeId, record);
    record.baseline = this.signature(nodeId);
  }

  addUnborn(nodeId: string, from: string): void {
    const record = emptyRecord();
    record.bornFrom = from;
    // Lines carried into the new scene were written before it existed.
    for (const [key, info] of this.records.get(from)?.info ?? []) record.info.set(key, info);
    this.records.set(nodeId, record);
  }

  forget(nodeId: string): void {
    const from = this.records.get(nodeId)?.bornFrom ?? null;
    this.records.delete(nodeId);
    for (const record of this.records.values()) {
      if (record.bornFrom === nodeId) record.bornFrom = from;
    }
  }

  isDirty(nodeId: string): boolean {
    const record = this.records.get(nodeId);
    if (!record) return false;
    if (record.bornFrom !== null) return this.drafts(nodeId).drafts.length > 0;
    return record.attempt !== null || this.signature(nodeId) !== record.baseline;
  }

  status(): SaveStatus {
    let status: SaveStatus = 'saved';
    for (const [nodeId, record] of this.records) {
      if (record.conflict) return 'conflict';
      if (record.error) status = 'failed';
      else if (status === 'saved' && this.isDirty(nodeId)) status = 'unsaved';
    }
    return status !== 'failed' && this.busy ? 'saving' : status;
  }

  /**
   * Compare the saved script with the scenes on screen. Returns the scenes to
   * load again. A scene with unsaved text is marked as a conflict instead.
   */
  reconcile(projection: ScriptDocumentProjection): string[] {
    const reload: string[] = [];
    // The saved script may already hold a save whose reply is still on its way.
    if (this.busy) return reload;
    for (const [nodeId, record] of this.records) {
      if (record.bornFrom !== null || record.attempt || this.hasUncertainChild(nodeId)) continue;
      const blocks = blocksOf(projection, nodeId);
      const same = sameRefs(record.refs, refsOf(blocks)) && this.sameLocks(record, blocks);
      if (same) record.conflict = null;
      else if (this.isDirty(nodeId)) record.conflict = blocks;
      else reload.push(nodeId);
    }
    this.io.changed();
    return reload;
  }

  /** Save the writer's version over text that changed elsewhere. */
  keepMine(nodeId: string): Promise<void> {
    const record = this.records.get(nodeId);
    if (!record?.conflict) return Promise.resolve();
    record.refs = refsOf(record.conflict);
    record.held = [];
    record.baseline = '';
    record.conflict = null;
    record.error = null;
    record.attempt = null;
    return this.flush();
  }

  /** Text changed on screen, so an earlier refusal may no longer apply. */
  edited(nodeId: string): void {
    const record = this.records.get(nodeId);
    if (record) record.error = null;
  }

  /** Save everything unsaved. Resolves when nothing more can be saved now. */
  flush(): Promise<void> {
    if (this.closed) return Promise.resolve();
    if (this.retryTimer !== null) clearTimeout(this.retryTimer);
    this.retryTimer = null;
    this.running ??= this.run().finally(() => {
      this.running = null;
      if (this.closed) return;
      this.io.changed();
      this.io.settled();
    });
    return this.running;
  }

  /** Stop saving. Results that arrive later are ignored. */
  close(): void {
    this.closed = true;
    if (this.retryTimer !== null) clearTimeout(this.retryTimer);
  }

  private async run(): Promise<void> {
    // Callers that ask for a save in the same tick share it.
    await Promise.resolve();
    while (!this.closed) {
      const nodeId = this.next();
      if (nodeId === null) return;
      this.io.changed();
      if (!(await this.save(nodeId))) return;
    }
  }

  private next(): string | null {
    for (const [nodeId, record] of this.records) {
      if (record.conflict || record.error || !this.isDirty(nodeId)) continue;
      if (record.bornFrom !== null) {
        if (record.attempt) return nodeId;
        const from = this.sourceOf(record);
        const source = this.records.get(from);
        if (!source || source.bornFrom !== null || source.conflict || source.error) continue;
        return source.attempt ? from : nodeId;
      }
      // Its text now belongs to a scene that is not saved yet. Saving this one
      // first would leave those lines nowhere if the app closed in between.
      if (!record.attempt && this.hasUnsavedChild(nodeId)) continue;
      return nodeId;
    }
    return null;
  }

  /** The scene to start from, passing over new scenes that are still empty. */
  private sourceOf(record: SceneRecord): string {
    let from = record.bornFrom ?? '';
    for (;;) {
      const source = this.records.get(from);
      if (!source || source.bornFrom === null || this.isDirty(from)) return from;
      from = source.bornFrom;
    }
  }

  private hasUncertainChild(nodeId: string): boolean {
    for (const { attempt } of this.records.values()) {
      const request = attempt?.request;
      if (request?.kind === 'start' && request.payload.source_node_id === nodeId) return true;
    }
    return false;
  }

  private sameLocks(record: SceneRecord, blocks: ScriptBlockProjection[]): boolean {
    const locked = blocks.filter((block) => block.locks.length > 0).map((block) => block.block.id);
    const known = new Set(
      [...record.info.values()].filter((info) => info.locked).map((info) => info.blockId),
    );
    return locked.length === known.size && locked.every((id) => known.has(id));
  }

  private hasUnsavedChild(nodeId: string): boolean {
    for (const [child, record] of this.records) {
      if (record.bornFrom === null || record.error || !this.isDirty(child)) continue;
      if (this.sourceOf(record) === nodeId) return true;
    }
    return false;
  }

  /** Returns false when saving should stop for now. */
  private async save(nodeId: string): Promise<boolean> {
    const record = this.records.get(nodeId);
    if (!record) return true;
    const attempt = record.attempt ?? this.prepare(nodeId, record);
    record.attempt = attempt;
    const { request } = attempt;
    const source = request.payload.source_node_id;
    try {
      const projection =
        request.kind === 'revise'
          ? await this.io.revise(request.payload, attempt.commandId)
          : await this.io.start(request.payload, attempt.commandId);
      if (this.closed) return false;
      this.retries = 0;
      record.attempt = null;
      if (request.kind === 'start') {
        record.bornFrom = null;
        this.accept(source, projection, attempt.sent);
        this.accept(nodeId, projection, request.started);
      } else {
        this.accept(nodeId, projection, attempt.sent);
      }
      return true;
    } catch (error) {
      if (this.closed) return false;
      if (!isRefusal(error)) {
        const delay = RETRY_MS[Math.min(this.retries, RETRY_MS.length - 1)];
        this.retries += 1;
        this.retryTimer = setTimeout(() => void this.flush(), delay);
        return false;
      }
      record.attempt = null;
      const refused = this.records.get(source);
      try {
        const blocks = blocksOf(await this.io.refresh(), source);
        if (refused && !sameRefs(refused.refs, refsOf(blocks))) {
          refused.conflict = blocks;
          return true;
        }
      } catch {
        // The refusal below is still the useful thing to report.
      }
      record.error = message(error);
      return true;
    }
  }

  private prepare(nodeId: string, record: SceneRecord): Attempt {
    const own = this.drafts(nodeId);
    const base = { commandId: this.io.createCommandId() };
    if (record.bornFrom !== null) {
      const from = this.sourceOf(record);
      const kept = this.drafts(from);
      const heading = own.drafts[0]?.text.split('\n')[0]?.trim() ?? '';
      return {
        ...base,
        sent: kept,
        request: {
          kind: 'start',
          started: own,
          payload: {
            document_id: this.io.documentId,
            source_node_id: from,
            new_node_id: nodeId,
            new_node_name: heading.toUpperCase().slice(0, 120) || 'New scene',
            expected_blocks: this.records.get(from)?.refs ?? [],
            blocks: kept.drafts,
            new_blocks: own.drafts.map(({ block_kind, text }) => ({ block_kind, text })),
          },
        },
      };
    }
    return {
      ...base,
      sent: own,
      request: {
        kind: 'revise',
        payload: {
          document_id: this.io.documentId,
          source_node_id: nodeId,
          expected_blocks: record.refs,
          blocks: own.drafts,
        },
      },
    };
  }

  /** The backend returns blocks in the order they were sent. */
  private accept(nodeId: string, projection: ScriptDocumentProjection, sent: Drafts): void {
    const record = this.records.get(nodeId);
    if (!record) return;
    const blocks = blocksOf(projection, nodeId);
    if (blocks.length !== sent.drafts.length) {
      record.conflict = blocks;
      return;
    }
    record.refs = refsOf(blocks);
    record.info = new Map();
    record.held = record.held.filter(({ keys }) => sent.keys.some((item) => item[0] === keys[0]));
    blocks.forEach((block, index) => remember(record, block, sent.keys[index] ?? []));
    // What was sent, so that a difference in the reply can never cause a save
    // to repeat forever.
    record.baseline = signatureOf(
      sent.drafts.map((draft, index) => ({ ...draft, block_id: blocks[index]?.block.id })),
    );
    record.error = null;
  }

  private signature(nodeId: string): string {
    return signatureOf(this.drafts(nodeId).drafts);
  }

  private drafts(nodeId: string): Drafts {
    const record = this.records.get(nodeId);
    const available = new Set(
      record?.bornFrom === null ? record.refs.map((ref) => ref.block_id) : [],
    );
    const result: Drafts = { drafts: [], keys: [] };
    for (const line of this.io.lines(nodeId) ?? []) {
      if (line.text.trim() === '') continue;
      const held = record?.held.find(({ keys }) => keys.includes(line.key));
      if (held) {
        if (held.keys[0] === line.key) {
          result.drafts.push(held.draft);
          result.keys.push(held.keys);
        }
        continue;
      }
      const blockId = record?.info.get(line.key)?.blockId;
      // An AI passage becomes one block per element. Its first keeps the id, and
      // a line brought back by undo after its block is gone is a new block.
      const known = blockId !== undefined && available.delete(blockId);
      result.drafts.push({
        ...(known ? { block_id: blockId } : {}),
        block_kind: line.kind,
        text: line.text,
      });
      result.keys.push([line.key]);
    }
    return result;
  }
}

function emptyRecord(): SceneRecord {
  return {
    refs: [],
    baseline: '[]',
    info: new Map(),
    held: [],
    bornFrom: null,
    conflict: null,
    error: null,
    attempt: null,
  };
}

function signatureOf(drafts: SceneBlockDraft[]): string {
  return JSON.stringify(
    drafts.map(({ block_id, block_kind, text }) => [block_id ?? null, block_kind, text]),
  );
}

export function blocksOf(
  projection: ScriptDocumentProjection,
  nodeId: string,
): ScriptBlockProjection[] {
  return (
    projection.segments.find((segment) => segment.segment.source_node_id === nodeId)?.blocks ?? []
  );
}

function refsOf(blocks: ScriptBlockProjection[]): SceneBlockRef[] {
  return blocks.map((block) => ({
    block_id: block.block.id,
    revision_event_id: block.revision_event_id ?? '',
  }));
}

function sameRefs(left: SceneBlockRef[], right: SceneBlockRef[]): boolean {
  return (
    left.length === right.length &&
    left.every(
      (ref, index) =>
        ref.block_id === right[index]?.block_id &&
        ref.revision_event_id === right[index]?.revision_event_id,
    )
  );
}

export function isGenerated(block: ScriptBlockProjection): boolean {
  return block.spans.some((span) => span.provenance === 'ai_generated');
}

/** Spans are measured in UTF-8 bytes, so text is cut as bytes. */
function remember(record: SceneRecord, block: ScriptBlockProjection, keys: string[]): void {
  const bytes = new TextEncoder().encode(block.block.text);
  const decoder = new TextDecoder();
  const ai = block.spans
    .filter((span) => span.provenance === 'ai_generated')
    .flatMap((span) => decoder.decode(bytes.slice(span.start_byte, span.end_byte)).split('\n'))
    .map((line) => line.trim())
    .filter((line) => line !== '');
  const info = { blockId: block.block.id, ai: new Set(ai), locked: block.locks.length > 0 };
  for (const key of keys) record.info.set(key, info);
}
