<script lang="ts">
  let {
    notes,
    context,
    loading,
    onrefresh,
  }: {
    notes: string;
    context: { system: string; user: string } | null;
    loading: boolean;
    onrefresh: () => void;
  } = $props();
</script>

{#if notes.trim()}
  <details>
    <summary>What the AI is told</summary>
    {#if context}
      <div class="context-display">
        <details>
          <summary class="context-heading">Instructions</summary>
          <pre class="context-text">{context.system}</pre>
        </details>
        <details open>
          <summary class="context-heading">Story and scene</summary>
          <pre class="context-text">{context.user}</pre>
        </details>
      </div>
    {:else if loading}
      <p class="context-loading">Loading</p>
    {:else}
      <p class="context-loading">Nothing to show yet. Refresh to read it.</p>
    {/if}
    <button type="button" class="quiet-button" onclick={onrefresh} disabled={loading}>
      {loading ? 'Loading' : 'Refresh'}
    </button>
  </details>
{/if}
