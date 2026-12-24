<script lang="ts">
  import Menu from '../common/Menu.svelte';
  import type { ExportFormat } from '$lib/api.js';
  import { aiStatusState } from '$lib/stores/aiStatus.svelte.js';
  import { pageActions, pages } from '$lib/pages/pageSession.svelte.js';
  import { projectState } from '$lib/stores/project.svelte.js';
  import { setWorkspaceMode, workspaceModeState } from '$lib/stores/workspaceMode.svelte.js';
  import type { WorkspaceMode } from '$lib/stores/workspaceMode.svelte.js';
  import { toCheckCount } from '$lib/stores/toCheck.svelte.js';
  import { setPanel, setToCheck, workspaceLayout } from '$lib/stores/workspaceLayout.svelte.js';

  let {
    onexport,
    onleave,
    onshortcuts,
  }: {
    onexport: (format: ExportFormat) => void;
    onleave: () => void;
    onshortcuts: () => void;
  } = $props();

  const workspaces: { mode: WorkspaceMode; label: string }[] = [
    { mode: 'script', label: 'Script' },
    { mode: 'graph', label: 'Bible graph' },
    { mode: 'split', label: 'Both' },
  ];

  let toCheck = $derived(toCheckCount());
  let ai = $derived(aiStatusState.status);
  let aiLabel = $derived(ai?.connected ? `AI ready: ${ai.model ?? 'connected'}` : 'AI is offline');
</script>

<header class="toolbar">
  <button
    type="button"
    class="toolbar-button"
    aria-pressed={workspaceLayout.sidebar}
    onclick={() => setPanel('sidebar', !workspaceLayout.sidebar)}>Sidebar</button
  >
  <button type="button" class="toolbar-button" onclick={onleave}>All projects</button>
  <h1>{projectState.current?.name}</h1>

  <div class="workspaces" role="group" aria-label="Workspace">
    {#each workspaces as { mode, label } (mode)}
      <button
        type="button"
        class="toolbar-button"
        aria-pressed={workspaceModeState.mode === mode}
        onclick={() => setWorkspaceMode(mode)}>{label}</button
      >
    {/each}
  </div>

  <div class="end">
    <span class="ai" class:connected={ai?.connected} title={ai?.error ?? aiLabel}>{aiLabel}</span>
    <button
      type="button"
      class="toolbar-button"
      title="Ctrl+F"
      disabled={!pages.ready || workspaceModeState.mode === 'graph'}
      onclick={() => pageActions.openFind()}>Find</button
    >
    <Menu
      label="Export"
      items={[
        { label: 'PDF', shortcut: 'Ctrl+Shift+E', action: () => onexport('pdf') },
        { label: 'Final Draft (.fdx)', action: () => onexport('fdx') },
        { label: 'Fountain (.fountain)', action: () => onexport('fountain') },
      ]}
    />
    <Menu
      label="View"
      items={[
        {
          label: 'Focus on the page',
          shortcut: 'Ctrl+Shift+F',
          action: () => (workspaceLayout.focus = true),
        },
        {
          label: workspaceLayout.timeline ? 'Hide timeline' : 'Show timeline',
          action: () => setPanel('timeline', !workspaceLayout.timeline),
        },
        { label: 'Keyboard shortcuts', shortcut: 'F1', action: onshortcuts },
      ]}
    />
    <button
      type="button"
      class="toolbar-button"
      class:waiting={toCheck > 0}
      title="F8"
      aria-pressed={workspaceLayout.toCheck}
      onclick={() => setToCheck(!workspaceLayout.toCheck)}
      >To check{toCheck > 0 ? ` (${toCheck})` : ''}</button
    >
    <button
      type="button"
      class="toolbar-button"
      title="Ctrl+I"
      aria-pressed={workspaceLayout.details && !workspaceLayout.toCheck}
      onclick={() => setPanel('details', workspaceLayout.toCheck || !workspaceLayout.details)}
      >Scene details</button
    >
  </div>
</header>

<style>
  .toolbar {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: 4px;
    padding: 5px 8px;
    border-bottom: 1px solid var(--color-border-default);
    background: var(--color-bg-secondary);
  }

  h1 {
    margin: 0 12px 0 6px;
    overflow: hidden;
    font-size: 0.95rem;
    font-weight: 600;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .workspaces,
  .end {
    display: flex;
    align-items: center;
    gap: 2px;
  }

  .end {
    margin-left: auto;
  }

  .ai {
    max-width: 220px;
    margin-right: 8px;
    overflow: hidden;
    color: var(--color-text-muted);
    font-size: 0.8rem;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .ai.connected {
    color: var(--color-ai);
  }

  .toolbar :global(.toolbar-button) {
    padding: 4px 9px;
    border: 1px solid transparent;
    border-radius: 4px;
    background: none;
    color: var(--color-text-secondary);
    cursor: pointer;
    font: inherit;
    font-size: 0.85rem;
    white-space: nowrap;
  }

  .toolbar :global(.toolbar-button:hover:not(:disabled)) {
    background: var(--color-bg-elevated);
    color: var(--color-text-primary);
  }

  .toolbar :global(.toolbar-button[aria-pressed='true']) {
    border-color: var(--color-border-default);
    background: var(--color-bg-primary);
    color: var(--color-text-primary);
  }

  .toolbar .waiting {
    color: var(--color-warning);
  }

  .toolbar :global(.toolbar-button:disabled) {
    color: var(--color-text-muted);
    cursor: default;
  }
</style>
