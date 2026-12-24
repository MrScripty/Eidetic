<script lang="ts">
  import { onMount } from 'svelte';
  import { pageActions, pages } from '$lib/pages/pageSession.svelte.js';

  let input: HTMLInputElement | undefined = $state();
  let replacement = $state('');
  let count = $derived(
    pages.find.query === ''
      ? ''
      : pages.find.count === 0
        ? 'No matches'
        : `${pages.find.current + 1} of ${pages.find.count}`,
  );

  onMount(() => {
    input?.focus();
    input?.select();
  });

  function replace(all: boolean) {
    pageActions.replace(replacement, all);
    // With no matches left the buttons are disabled and would drop the focus.
    if (pages.find.count === 0) input?.focus();
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape') return;
    event.preventDefault();
    event.stopPropagation();
    pageActions.closeFind();
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="find" role="search" aria-label="Find in script" {onkeydown}>
  <label for="find-text">Find</label>
  <input
    id="find-text"
    bind:this={input}
    value={pages.find.query}
    oninput={(event) => pageActions.setQuery(event.currentTarget.value)}
    onkeydown={(event) => {
      if (event.key !== 'Enter') return;
      event.preventDefault();
      pageActions.stepFind(event.shiftKey ? -1 : 1);
    }}
  />
  <span class="count" role="status">{count}</span>
  <button type="button" disabled={pages.find.count === 0} onclick={() => pageActions.stepFind(-1)}
    >Previous</button
  >
  <button type="button" disabled={pages.find.count === 0} onclick={() => pageActions.stepFind(1)}
    >Next</button
  >
  <label for="replace-text">Replace with</label>
  <input
    id="replace-text"
    bind:value={replacement}
    onkeydown={(event) => {
      if (event.key !== 'Enter') return;
      event.preventDefault();
      replace(false);
    }}
  />
  <button type="button" disabled={pages.find.count === 0} onclick={() => replace(false)}
    >Replace</button
  >
  <button type="button" disabled={pages.find.count === 0} onclick={() => replace(true)}
    >Replace all</button
  >
  <button type="button" class="close" onclick={() => pageActions.closeFind()}>Close</button>
</div>

<style>
  .find {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding: 6px 12px;
    border-bottom: 1px solid var(--color-border-default);
    background: var(--color-bg-secondary);
    font-size: 0.85rem;
  }

  input {
    width: 150px;
    padding: 3px 8px;
    border: 1px solid var(--color-border-default);
    border-radius: 4px;
    background: var(--color-bg-primary);
    color: var(--color-text-primary);
    font: inherit;
  }

  .count {
    min-width: 72px;
    color: var(--color-text-secondary);
  }

  button {
    padding: 3px 10px;
    border: 1px solid var(--color-border-default);
    border-radius: 4px;
    background: none;
    color: var(--color-text-primary);
    cursor: pointer;
    font: inherit;
  }

  button:hover:not(:disabled) {
    background: var(--color-bg-elevated);
  }

  button:disabled {
    color: var(--color-text-muted);
    cursor: default;
  }

  .close {
    margin-left: auto;
  }
</style>
