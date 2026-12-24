<script lang="ts">
  import '../review/review.css';
  import {
    dismissFill,
    endFill,
    fillCounts,
    fillState,
    openFill,
  } from '$lib/stores/fillRun.svelte.js';
  import { sceneTitle, toCheckCount } from '$lib/stores/toCheck.svelte.js';
  import { fillSummary } from './fillText.js';
  import { setToCheck } from '$lib/stores/workspaceLayout.svelte.js';

  let run = $derived(fillState.shown ? fillState.run : null);
  let running = $derived(run?.state === 'running');
  let counts = $derived(run && fillCounts(run));
  let showScenes: HTMLButtonElement | undefined = $state();
  let writing = $derived(run?.items.find((item) => item.state === 'writing'));

  function stop() {
    // This button goes away, and the keyboard must not go with it.
    showScenes?.focus();
    void endFill();
  }
</script>

{#if run && counts}
  <section aria-label="Writing the missing scenes">
    {#if running}
      <progress max={counts.total} value={counts.written} aria-label="Scenes written"></progress>
    {/if}
    <p role="status">
      {#if fillState.stopping}
        Stopping
      {:else if running}
        {counts.written} of {counts.total} written{writing
          ? `. Now writing ${sceneTitle(writing.scene)}`
          : ''}
      {:else}
        {fillSummary(run)}
      {/if}
    </p>
    <div>
      {#if running}
        <button type="button" class="review-action" disabled={fillState.stopping} onclick={stop}
          >Stop</button
        >
      {:else if toCheckCount() > 0}
        <button type="button" class="review-action" onclick={() => setToCheck(true)}
          >See what to check</button
        >
      {/if}
      <button
        type="button"
        class="review-action"
        bind:this={showScenes}
        onclick={() => openFill(run.within)}>Show scenes</button
      >
      {#if !running}
        <button type="button" class="review-action" onclick={dismissFill}>Close</button>
      {/if}
    </div>
  </section>
{/if}

<style>
  section {
    display: flex;
    flex-shrink: 0;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 12px;
    padding: 6px 12px;
    border-top: 1px solid var(--color-ai);
    background: var(--color-bg-secondary);
    font-size: 0.85rem;
  }

  p {
    flex: 1;
    min-width: 200px;
    margin: 0;
  }

  progress {
    width: 120px;
    height: 6px;
    appearance: none;
  }

  progress::-webkit-progress-bar {
    border-radius: 3px;
    background: var(--color-border-default);
  }

  progress::-webkit-progress-value {
    border-radius: 3px;
    background: var(--color-ai);
  }

  div {
    display: flex;
    gap: 6px;
  }
</style>
