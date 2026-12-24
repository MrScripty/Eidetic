<script lang="ts">
  let {
    hasNote,
    locked,
    generating,
    busyElsewhere,
    childLevelName,
    hasChildren,
    tokenCount,
    error,
    ongenerate,
  }: {
    hasNote: boolean;
    locked: boolean;
    generating: boolean;
    busyElsewhere: boolean;
    childLevelName: string | null;
    hasChildren: boolean;
    tokenCount: number;
    error: string | null;
    ongenerate: () => void;
  } = $props();

  let action = $derived(
    hasChildren ? `Write every ${childLevelName?.toLowerCase()} with AI` : 'Write the rest with AI',
  );
  let explanation = $derived(
    locked
      ? 'This clip is locked. Unlock it to let the AI write here.'
      : !hasNote
        ? 'Add a note first. The AI writes from it.'
        : busyElsewhere
          ? 'The AI is writing another scene.'
          : 'Your own lines are kept. AI writing appears in blue.',
  );
</script>

<section class="generation" aria-label="AI writing">
  {#if error}
    <p class="error" role="alert">{error} Nothing in the script was changed.</p>
  {/if}
  <button
    type="button"
    class="generate"
    onclick={ongenerate}
    disabled={!hasNote || locked || generating || busyElsewhere}
  >
    {generating ? 'Writing' : error ? 'Generate again' : action}
  </button>
  <p role="status">
    {generating ? `${tokenCount} words and marks so far` : explanation}
  </p>
</section>

<style>
  .generation {
    display: grid;
    gap: 6px;
  }

  .generate {
    padding: 7px 12px;
    border: 1px solid var(--color-ai);
    border-radius: 4px;
    background: none;
    color: var(--color-ai);
    cursor: pointer;
    font: inherit;
    font-weight: 600;
  }

  .generate:hover:not(:disabled) {
    background: var(--color-bg-elevated);
  }

  .generate:disabled {
    border-color: var(--color-border-default);
    color: var(--color-text-muted);
    cursor: default;
  }

  p {
    margin: 0;
    color: var(--color-text-secondary);
    font-size: 0.8rem;
  }

  .error {
    padding: 8px 10px;
    border: 1px solid var(--color-danger-border);
    border-radius: 4px;
    background: var(--color-danger-bg);
    color: var(--color-text-primary);
  }
</style>
