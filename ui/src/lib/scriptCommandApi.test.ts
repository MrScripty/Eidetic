import { afterEach, describe, expect, it, vi } from 'vitest';

import { setScriptLock } from './commandApi.js';

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('script command api helpers', () => {
  it('uses desktop script commands when Tauri transport is available', async () => {
    const lockResponse = {
      outcome: 'recorded',
      projection: {
        version: 6,
        payload: {
          document: {
            id: 'script.document.main',
            title: 'Pilot',
            sort_order: 0,
          },
          segments: [],
        },
      },
    };
    const invoke = vi.fn().mockResolvedValueOnce(lockResponse);
    vi.stubGlobal('window', {
      __TAURI__: {
        core: { invoke },
      },
    });
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);

    await setScriptLock(
      {
        lock_id: 'script.lock.action-1',
        span_id: 'script.block.action-1.span.main',
        reason: 'User approved wording.',
      },
      'command-lock-1',
    );

    expect(invoke).toHaveBeenCalledExactlyOnceWith('command_script_lock', {
      command: expect.objectContaining({ id: 'command-lock-1' }),
    });
    expect(fetchMock).not.toHaveBeenCalled();
  });
});
