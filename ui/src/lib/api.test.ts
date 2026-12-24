import { afterEach, describe, expect, it, vi } from 'vitest';

import {
  createProject,
  deleteReference,
  exportScript,
  generateContent,
  generateChildren,
  getAiContext,
  getAiStatus,
  getFillStatus,
  getProject,
  importScript,
  layoutScript,
  listModels,
  listProjects,
  listReferences,
  readScriptBlocks,
  previewFill,
  saveProject,
  startFill,
  stopFill,
  updateAiConfig,
  updateProject,
  uploadReference,
} from './api.js';

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('api request handling', () => {
  it('requires desktop transport', async () => {
    vi.stubGlobal('window', {});

    await expect(getProject()).rejects.toThrow('desktop transport is unavailable');
  });

  it('uses the desktop project command when Tauri transport is available', async () => {
    const invoke = vi.fn().mockResolvedValue({ name: 'Desktop Project', premise: '' });
    vi.stubGlobal('window', {
      __TAURI__: {
        core: { invoke },
      },
    });
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);

    await expect(getProject()).resolves.toMatchObject({
      name: 'Desktop Project',
    });
    expect(invoke).toHaveBeenCalledWith('project_get', undefined);
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('uses desktop project mutation commands when Tauri transport is available', async () => {
    const invoke = vi
      .fn()
      .mockResolvedValueOnce({ name: 'Created', premise: '' })
      .mockResolvedValueOnce({ name: 'Renamed', premise: 'New premise' })
      .mockResolvedValueOnce({ saved: '/tmp/project.db' })
      .mockResolvedValueOnce([]);
    vi.stubGlobal('window', {
      __TAURI__: {
        core: { invoke },
      },
    });
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);

    await createProject('Created', 'multi_cam');
    await updateProject({ name: 'Renamed', premise: 'New premise' });
    await saveProject('/tmp/project.db');
    await listProjects();

    expect(invoke).toHaveBeenNthCalledWith(1, 'project_create', {
      name: 'Created',
      template: 'multi_cam',
    });
    expect(invoke).toHaveBeenNthCalledWith(2, 'project_update', {
      name: 'Renamed',
      premise: 'New premise',
    });
    expect(invoke).toHaveBeenNthCalledWith(3, 'project_save', {
      path: '/tmp/project.db',
    });
    expect(invoke).toHaveBeenNthCalledWith(4, 'project_list', undefined);
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('uses desktop AI status and config commands when Tauri transport is available', async () => {
    const invoke = vi
      .fn()
      .mockResolvedValueOnce({
        backend: 'llama_cpp',
        model: 'served-model',
        connected: true,
        message: 'ok',
      })
      .mockResolvedValueOnce({
        backend_type: 'llama_cpp',
        model: 'served-model',
        temperature: 0.4,
        max_tokens: 2048,
        base_url: 'http://127.0.0.1:18080/v1',
        api_key: null,
      });
    vi.stubGlobal('window', {
      __TAURI__: {
        core: { invoke },
      },
    });
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);

    await getAiStatus();
    await updateAiConfig({ model: 'served-model', temperature: 0.4 });

    expect(invoke).toHaveBeenNthCalledWith(1, 'ai_status', undefined);
    expect(invoke).toHaveBeenNthCalledWith(2, 'ai_config_update', {
      updates: { model: 'served-model', temperature: 0.4 },
    });
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('uses the desktop AI context command when Tauri transport is available', async () => {
    const invoke = vi.fn().mockResolvedValue({
      system: 'system prompt',
      user: 'user prompt',
    });
    vi.stubGlobal('window', {
      __TAURI__: {
        core: { invoke },
      },
    });
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);

    await getAiContext('00000000-0000-0000-0000-000000000001');

    expect(invoke).toHaveBeenCalledWith('ai_context_preview', {
      nodeId: '00000000-0000-0000-0000-000000000001',
    });
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('passes explicit fictional time through preview and generation without inferring it', async () => {
    const invoke = vi.fn().mockResolvedValue({});
    vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
    await getAiContext('node-a', 0);
    await generateContent('node-a', 1234);
    await generateChildren('node-a', 2345);
    expect(invoke).toHaveBeenNthCalledWith(1, 'ai_context_preview', {
      nodeId: 'node-a',
      storyTimeMs: 0,
    });
    expect(invoke).toHaveBeenNthCalledWith(2, 'ai_generate_content', {
      request: { node_id: 'node-a', story_time_ms: 1234 },
    });
    expect(invoke).toHaveBeenNthCalledWith(3, 'ai_generate_children', {
      request: { node_id: 'node-a', story_time_ms: 2345 },
    });
  });

  it('rejects invalid or lossy fictional time before invoking the desktop', () => {
    const invoke = vi.fn();
    vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
    for (const time of [
      -1,
      0.5,
      Number.NaN,
      Number.POSITIVE_INFINITY,
      Number.MAX_SAFE_INTEGER + 1,
    ]) {
      expect(() => getAiContext('node-a', time)).toThrow(RangeError);
      expect(() => generateContent('node-a', time)).toThrow(RangeError);
      expect(() => generateChildren('node-a', time)).toThrow(RangeError);
    }
    expect(invoke).not.toHaveBeenCalled();
  });

  it('uses the desktop child generation command when Tauri transport is available', async () => {
    const invoke = vi.fn().mockResolvedValue({
      id: 'child_plan.test',
      parent_node_id: '00000000-0000-0000-0000-000000000001',
      target_child_level: 'Scene',
      children: [],
    });
    vi.stubGlobal('window', {
      __TAURI__: {
        core: { invoke },
      },
    });
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);

    await generateChildren('00000000-0000-0000-0000-000000000001');

    expect(invoke).toHaveBeenCalledWith('ai_generate_children', {
      request: { node_id: '00000000-0000-0000-0000-000000000001' },
    });
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('uses desktop script generation commands when Tauri transport is available', async () => {
    const invoke = vi
      .fn()
      .mockResolvedValueOnce({
        status: 'started',
        node_id: '00000000-0000-0000-0000-000000000001',
      })
      .mockResolvedValueOnce({
        status: 'started',
        parent_node_id: '00000000-0000-0000-0000-000000000002',
        child_count: 3,
      });
    vi.stubGlobal('window', {
      __TAURI__: {
        core: { invoke },
      },
    });
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);

    await generateContent('00000000-0000-0000-0000-000000000001');
    await previewFill('act');
    await startFill({ within: null, around_my_lines: true });
    await stopFill();
    await getFillStatus();

    expect(invoke).toHaveBeenNthCalledWith(1, 'ai_generate_content', {
      request: { node_id: '00000000-0000-0000-0000-000000000001' },
    });
    expect(invoke).toHaveBeenNthCalledWith(2, 'ai_fill_preview', { request: { within: 'act' } });
    expect(invoke).toHaveBeenNthCalledWith(3, 'ai_fill_start', {
      request: { within: null, around_my_lines: true },
    });
    expect(invoke).toHaveBeenNthCalledWith(4, 'ai_fill_stop', undefined);
    expect(invoke).toHaveBeenNthCalledWith(5, 'ai_fill_status', undefined);
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('uses the desktop model list command when Tauri transport is available', async () => {
    const invoke = vi.fn().mockResolvedValue({
      models: [],
      total_count: 0,
    });
    vi.stubGlobal('window', {
      __TAURI__: {
        core: { invoke },
      },
    });
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);

    await listModels({ q: 'llama', model_type: 'llm', limit: 25, offset: 5 });

    expect(invoke).toHaveBeenCalledWith('model_list', {
      params: {
        q: 'llama',
        model_type: 'llm',
        limit: 25,
        offset: 5,
      },
    });
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('exports, imports and lays out the screenplay through desktop commands', async () => {
    const invoke = vi
      .fn()
      .mockResolvedValueOnce({ path: '/home/writer/Pilot.fdx' })
      .mockResolvedValueOnce({ project: { name: 'Pilot' }, notices: [] })
      .mockResolvedValueOnce({ page_count: 1, breaks: [], continued: [] })
      .mockResolvedValueOnce([[{ kind: 'action', text: 'Rain.' }]]);
    vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
    const lines = [{ kind: 'action' as const, text: 'Rain.' }];

    await expect(exportScript('fdx')).resolves.toEqual({ path: '/home/writer/Pilot.fdx' });
    await importScript('Pilot.fountain', 'INT. CAFE - DAY');
    await layoutScript(lines);
    await readScriptBlocks([{ ...lines[0]!, generated: true }]);

    expect(invoke.mock.calls).toEqual([
      ['script_export', { format: 'fdx' }],
      ['script_import', { request: { file_name: 'Pilot.fountain', text: 'INT. CAFE - DAY' } }],
      ['script_layout', { elements: lines }],
      ['script_read_blocks', { blocks: [{ kind: 'action', text: 'Rain.', generated: true }] }],
    ]);
  });

  it('uses desktop reference commands when Tauri transport is available', async () => {
    const invoke = vi
      .fn()
      .mockResolvedValueOnce([])
      .mockResolvedValueOnce({
        id: 'reference-1',
        name: 'Tone Guide',
        content: 'Keep turns precise.',
        doc_type: 'StyleGuide',
      })
      .mockResolvedValueOnce({ deleted: true });
    vi.stubGlobal('window', {
      __TAURI__: {
        core: { invoke },
      },
    });
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);

    await listReferences();
    await uploadReference('Tone Guide', 'Keep turns precise.', 'StyleGuide');
    await deleteReference('00000000-0000-0000-0000-000000000001');

    expect(invoke).toHaveBeenNthCalledWith(1, 'reference_list', undefined);
    expect(invoke).toHaveBeenNthCalledWith(2, 'reference_upload', {
      request: {
        name: 'Tone Guide',
        content: 'Keep turns precise.',
        doc_type: 'StyleGuide',
      },
    });
    expect(invoke).toHaveBeenNthCalledWith(3, 'reference_delete', {
      id: '00000000-0000-0000-0000-000000000001',
    });
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('normalizes desktop command errors', async () => {
    vi.stubGlobal('window', {
      __TAURI__: {
        core: {
          invoke: vi.fn().mockRejectedValue({ kind: 'not_found', message: 'no project loaded' }),
        },
      },
    });

    await expect(getProject()).rejects.toThrow('no project loaded');
  });
});
