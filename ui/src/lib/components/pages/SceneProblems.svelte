<script lang="ts">
  import { pageActions, pages } from '$lib/pages/pageSession.svelte.js';
</script>

{#each pages.problems as problem (problem.nodeId)}
  <section class="problem" role="alert">
    <p>
      {#if problem.removed}
        <strong>{problem.title}</strong> was removed from the timeline before your last changes were saved.
        Copy anything you need from it first.
      {:else if problem.saved !== null}
        <strong>{problem.title}</strong> was changed somewhere else while you were writing. Your version
        is on the page and is not saved.
      {:else}
        <strong>{problem.title}</strong> could not be saved. {problem.error} Your text is still on the
        page.
      {/if}
    </p>
    {#if problem.saved !== null && !problem.removed}
      <details>
        <summary>Read the saved version</summary>
        <pre>{problem.saved || 'The saved scene is empty.'}</pre>
      </details>
    {/if}
    <div class="actions">
      <button type="button" onclick={() => pageActions.goTo(problem.nodeId)}>Show scene</button>
      {#if problem.removed}
        <button type="button" onclick={() => pageActions.useSaved(problem.nodeId)}
          >Remove my text</button
        >
      {:else if problem.saved !== null}
        <button type="button" onclick={() => void pageActions.keepMine(problem.nodeId)}
          >Keep my version</button
        >
        <button type="button" onclick={() => pageActions.useSaved(problem.nodeId)}
          >Use the saved version</button
        >
      {:else}
        <button type="button" onclick={() => void pageActions.retry(problem.nodeId)}
          >Save again</button
        >
      {/if}
    </div>
  </section>
{/each}

<style>
  .problem {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 16px;
    max-height: 40%;
    padding: 8px 12px;
    overflow: auto;
    border-bottom: 1px solid var(--color-danger-border);
    background: var(--color-danger-bg);
    font-size: 0.85rem;
  }

  p {
    flex: 1 1 320px;
    margin: 0;
  }

  details {
    order: 3;
    flex-basis: 100%;
  }

  pre {
    margin: 6px 0 0;
    font-family: 'Courier Prime', 'Courier New', monospace;
    white-space: pre-wrap;
  }

  .actions {
    display: flex;
    gap: 8px;
  }

  button {
    padding: 3px 10px;
    border: 1px solid var(--color-border-default);
    border-radius: 4px;
    background: var(--color-bg-secondary);
    color: var(--color-text-primary);
    cursor: pointer;
    font: inherit;
  }

  button:hover {
    background: var(--color-bg-elevated);
  }
</style>
