import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { ScriptBlockProjection, ScriptDocumentProjection } from '$lib/scriptTypes.js';
import { SceneSaves } from './sceneSaves.js';
import type { Line } from './schema.js';

type Saved = Record<string, ScriptBlockProjection[]>;

function block(
  id: string,
  text: string,
  options: { revision?: string; ai?: boolean; locked?: boolean } = {},
): ScriptBlockProjection {
  const { revision = `${id}.1`, ai = false, locked = false } = options;
  return {
    block: { id, segment_id: 'segment', block_kind: 'action', text, sort_order: 0 },
    revision_event_id: revision,
    spans: [
      {
        id: `${id}.span`,
        block_id: id,
        start_byte: 0,
        end_byte: new TextEncoder().encode(text).length,
        provenance: ai ? 'ai_generated' : 'user_edited',
        created_event_id: revision,
        sort_order: 0,
      },
    ],
    locks: locked ? [{ id: `${id}.lock`, span_id: `${id}.span`, locked_event_id: 'lock' }] : [],
  } as unknown as ScriptBlockProjection;
}

function script(saved: Saved): ScriptDocumentProjection {
  return {
    document: { id: 'main', title: 'Pilot', sort_order: 0 },
    segments: Object.entries(saved).map(([nodeId, blocks]) => ({
      segment: { id: `segment.${nodeId}`, document_id: 'main', source_node_id: nodeId },
      blocks,
    })),
  } as unknown as ScriptDocumentProjection;
}

function refusal(text: string): Error {
  return new Error(text, { cause: { kind: 'conflict' } });
}

let screen: Record<string, Line[]>;
let saved: Saved;
let ids: number;
const revise = vi.fn();
const start = vi.fn();
const refresh = vi.fn();
let saves: SceneSaves;

const line = (key: string, text: string): Line => ({ key, kind: 'action', text });

function open(nodeId: string, blocks: ScriptBlockProjection[]): void {
  saved[nodeId] = blocks;
  screen[nodeId] = blocks.map(({ block: { id, text } }) => line(id, text));
  saves.load(
    nodeId,
    blocks,
    blocks.map(({ block: { id } }) => [id]),
  );
}

/** Saves the way the backend does: known ids keep theirs, new ones are given. */
function write(nodeId: string, drafts: { block_id?: string; text: string }[]): void {
  saved[nodeId] = drafts.map(({ block_id, text }, index) =>
    block(block_id ?? `${nodeId}.new${index}`, text, { revision: `saved.${++ids}` }),
  );
}

beforeEach(() => {
  vi.useFakeTimers();
  screen = {};
  saved = {};
  ids = 0;
  revise.mockReset().mockImplementation(async (payload) => {
    write(payload.source_node_id, payload.blocks);
    return script(saved);
  });
  start.mockReset().mockImplementation(async (payload) => {
    write(payload.source_node_id, payload.blocks);
    write(payload.new_node_id, payload.new_blocks);
    return script(saved);
  });
  refresh.mockReset().mockImplementation(async () => script(saved));
  let command = 0;
  saves = new SceneSaves({
    documentId: 'main',
    lines: (nodeId) => screen[nodeId] ?? null,
    createCommandId: () => `command-${++command}`,
    revise,
    start,
    refresh,
    changed: vi.fn(),
    settled: vi.fn(),
  });
});

describe('saving a scene', () => {
  it('sends every written line with the revisions it was based on, then rests', async () => {
    open('one', [block('a', 'First.'), block('b', 'Second.')]);
    screen.one = [line('a', 'First, changed.'), line('n', '  '), line('m', 'New — 雨.')];
    expect(saves.status()).toBe('unsaved');
    await saves.flush();
    expect(revise).toHaveBeenCalledExactlyOnceWith(
      {
        document_id: 'main',
        source_node_id: 'one',
        expected_blocks: [
          { block_id: 'a', revision_event_id: 'a.1' },
          { block_id: 'b', revision_event_id: 'b.1' },
        ],
        blocks: [
          { block_id: 'a', block_kind: 'action', text: 'First, changed.' },
          { block_kind: 'action', text: 'New — 雨.' },
        ],
      },
      'command-1',
    );
    expect(saves.status()).toBe('saved');
    await saves.flush();
    expect(revise).toHaveBeenCalledTimes(1);
  });

  it('keeps words typed while a save is on its way and saves them next', async () => {
    open('one', [block('a', 'First.')]);
    screen.one = [line('a', 'First draft.')];
    revise.mockImplementationOnce(async (payload) => {
      screen.one = [line('a', 'First draft, and more.')];
      write('one', payload.blocks);
      return script(saved);
    });
    await saves.flush();
    expect(revise.mock.calls.map(([payload]) => payload.blocks[0].text)).toEqual([
      'First draft.',
      'First draft, and more.',
    ]);
    expect(revise.mock.calls[1]![0].expected_blocks).toEqual([
      { block_id: 'a', revision_event_id: 'saved.1' },
    ]);
  });

  it('repeats a save of unknown result unchanged, with the same command', async () => {
    open('one', [block('a', 'First.')]);
    screen.one = [line('a', 'Changed.')];
    revise.mockRejectedValueOnce(new Error('connection lost'));
    await saves.flush();
    expect(saves.status()).toBe('unsaved');
    screen.one = [line('a', 'Changed again.')];
    await vi.advanceTimersByTimeAsync(2000);
    expect(revise.mock.calls[1]).toEqual(revise.mock.calls[0]);
    expect(revise.mock.calls[2]![0].blocks[0].text).toBe('Changed again.');
    expect(revise.mock.calls[2]![1]).toBe('command-2');
    expect(saves.status()).toBe('saved');
  });

  it('reports a refusal once and tries again only after an edit', async () => {
    open('one', [block('a', 'First.')]);
    screen.one = [line('a', 'Changed.')];
    revise.mockRejectedValueOnce(refusal('That text is locked.'));
    await saves.flush();
    expect(saves.records.get('one')?.error).toBe('That text is locked.');
    expect(saves.status()).toBe('failed');
    await saves.flush();
    expect(revise).toHaveBeenCalledTimes(1);
    saves.edited('one');
    await saves.flush();
    expect(saves.status()).toBe('saved');
  });
});

describe('text changed elsewhere', () => {
  it('loads it when nothing here is unsaved', () => {
    open('one', [block('a', 'First.')]);
    saved.one = [block('a', 'From elsewhere.', { revision: 'a.2' })];
    expect(saves.reconcile(script(saved))).toEqual(['one']);
  });

  it('never overwrites a draft, and saves over it only when the writer says so', async () => {
    open('one', [block('a', 'First.')]);
    screen.one = [line('a', 'My draft.')];
    saved.one = [block('a', 'From elsewhere.', { revision: 'a.2' })];
    expect(saves.reconcile(script(saved))).toEqual([]);
    expect(saves.status()).toBe('conflict');
    await saves.flush();
    expect(revise).not.toHaveBeenCalled();
    await saves.keepMine('one');
    expect(revise.mock.calls[0]![0]).toMatchObject({
      expected_blocks: [{ block_id: 'a', revision_event_id: 'a.2' }],
      blocks: [{ text: 'My draft.' }],
    });
    expect(saves.status()).toBe('saved');
  });

  it('turns a refused stale save into the same choice', async () => {
    open('one', [block('a', 'First.')]);
    screen.one = [line('a', 'My draft.')];
    saved.one = [block('a', 'From elsewhere.', { revision: 'a.2' })];
    revise.mockRejectedValueOnce(refusal('The scene changed.'));
    await saves.flush();
    expect(saves.records.get('one')?.conflict).toEqual(saved.one);
    expect(screen.one).toEqual([line('a', 'My draft.')]);
  });
});

describe('locks and authorship', () => {
  it('sends a locked passage back whole, however many lines show it', async () => {
    const passage = block('p', 'MARA\nWait.', { ai: true, locked: true });
    saved.one = [passage];
    screen.one = [
      { key: 'p1', kind: 'character', text: 'MARA' },
      { key: 'p2', kind: 'dialogue', text: 'Wait.' },
    ];
    saves.load('one', [passage], [['p1', 'p2']]);
    screen.one.push(line('n', 'My line.'));
    expect(saves.records.get('one')?.info.get('p2')).toMatchObject({ locked: true });
    expect(saves.records.get('one')?.info.get('p2')?.ai.has('Wait.')).toBe(true);
    await saves.flush();
    expect(revise.mock.calls[0]![0].blocks).toEqual([
      { block_id: 'p', block_kind: 'action', text: 'MARA\nWait.' },
      { block_kind: 'action', text: 'My line.' },
    ]);
  });
});

describe('a new scene', () => {
  it('saves what moved out and the new scene together', async () => {
    open('one', [block('a', 'Stays.'), block('b', 'int. pier')]);
    screen.one = [line('a', 'Stays.')];
    screen.two = [{ key: 'b', kind: 'scene_heading', text: 'int. pier' }];
    saves.addUnborn('two', 'one');
    await saves.flush();
    expect(revise).not.toHaveBeenCalled();
    expect(start).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({
        source_node_id: 'one',
        new_node_id: 'two',
        new_node_name: 'INT. PIER',
        blocks: [{ block_id: 'a', block_kind: 'action', text: 'Stays.' }],
        new_blocks: [{ block_kind: 'scene_heading', text: 'int. pier' }],
      }),
      'command-1',
    );
    expect(saves.status()).toBe('saved');
  });

  it('waits for words, and one that stays empty is passed over', async () => {
    open('one', [block('a', 'Stays.')]);
    screen.two = [line('x', '')];
    screen.three = [line('y', 'Words.')];
    saves.addUnborn('two', 'one');
    saves.addUnborn('three', 'two');
    await saves.flush();
    expect(start).toHaveBeenCalledTimes(1);
    expect(start.mock.calls[0]![0]).toMatchObject({
      source_node_id: 'one',
      new_node_id: 'three',
    });
  });
});
