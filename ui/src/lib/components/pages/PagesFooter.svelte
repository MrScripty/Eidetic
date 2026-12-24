<script lang="ts">
  import { ELEMENTS } from '$lib/pages/elements.js';
  import { pageActions, pages } from '$lib/pages/pageSession.svelte.js';
  import { toCheckCount } from '$lib/stores/toCheck.svelte.js';
  import { setToCheck, workspaceLayout } from '$lib/stores/workspaceLayout.svelte.js';
  import type { ScriptBlockKind } from '$lib/scriptTypes.js';

  const STATUS = {
    saved: 'Saved',
    unsaved: 'Not saved yet',
    saving: 'Saving',
    failed: 'Not saved',
    conflict: 'Not saved',
  } as const;

  let toCheck = $derived(toCheckCount());
  let unwritten = $derived(pages.scenes.filter((scene) => !scene.written).length);
</script>

<footer>
  <label for="element">Element</label>
  <select
    id="element"
    value={pages.element ?? 'action'}
    disabled={!pages.ready}
    onchange={(event) => pageActions.setElement(event.currentTarget.value as ScriptBlockKind)}
  >
    {#each ELEMENTS as { kind, label } (kind)}
      <option value={kind}>{label}</option>
    {/each}
  </select>
  <button type="button" disabled={!pages.canUndo} onclick={pageActions.undo}>Undo</button>
  <button type="button" disabled={!pages.canRedo} onclick={pageActions.redo}>Redo</button>
  {#if unwritten > 0}
    <button type="button" title="Ctrl+J" onclick={pageActions.nextUnwritten}
      >Next unwritten scene ({unwritten})</button
    >
  {/if}
  {#if toCheck > 0}
    <button type="button" class="check" title="F8" onclick={() => setToCheck(true)}
      >{toCheck} to check</button
    >
  {/if}
  {#if workspaceLayout.focus}
    <button type="button" title="Escape" onclick={() => (workspaceLayout.focus = false)}
      >Leave focus mode</button
    >
  {/if}
  <span class="page">Page {pages.page} of {pages.pageCount}</span>
  <span class="status" data-status={pages.status} role="status">{STATUS[pages.status]}</span>
</footer>

<style>
  footer {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: 8px;
    padding: 4px 12px;
    border-top: 1px solid var(--color-border-default);
    background: var(--color-bg-secondary);
    color: var(--color-text-secondary);
    font-size: 0.8rem;
    white-space: nowrap;
  }

  select,
  button {
    padding: 2px 8px;
    border: 1px solid transparent;
    border-radius: 4px;
    background: none;
    color: var(--color-text-primary);
    cursor: pointer;
    font: inherit;
  }

  select {
    border-color: var(--color-border-default);
    background: var(--color-bg-primary);
  }

  button:hover:not(:disabled) {
    background: var(--color-bg-elevated);
  }

  button:disabled {
    color: var(--color-text-muted);
    cursor: default;
  }

  .check {
    color: var(--color-warning);
  }

  .page {
    margin-left: auto;
  }

  .status {
    min-width: 84px;
    text-align: right;
  }

  .status[data-status='failed'],
  .status[data-status='conflict'] {
    color: var(--color-danger-light);
  }
</style>
