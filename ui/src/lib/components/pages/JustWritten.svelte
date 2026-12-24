<script lang="ts">
  import '../review/review.css';
  import { closeJustWritten, sceneDecisions } from '$lib/stores/sceneDecisions.svelte.js';
  import { editorState } from '$lib/stores/editor.svelte.js';
  import { sceneTitle } from '$lib/stores/toCheck.svelte.js';
  import { setPanel, setToCheck } from '$lib/stores/workspaceLayout.svelte.js';

  const SHOWN = 3;

  let written = $derived(sceneDecisions.justWritten);
  let shown = $derived(written?.decided.slice(0, SHOWN) ?? []);
  let more = $derived((written?.decided.length ?? 0) - shown.length);

  function showDetails() {
    if (written) editorState.selectedNodeId = written.nodeId;
    setPanel('details', true);
  }
</script>

{#if written}
  <section aria-label="What the AI decided" role="status">
    <div class="text">
      <p>
        <strong>{sceneTitle({ node_id: written.nodeId, title: 'The scene' })}</strong> is written.
        {#if shown.length > 0}Later scenes will follow what the AI decided here:{/if}
      </p>
      {#if shown.length > 0}
        <ul>
          {#each shown as statement (statement.fact)}<li>{statement.says}</li>{/each}
          {#if more > 0}<li class="more">and {more} more</li>{/if}
        </ul>
      {/if}
      {#if written.unplanned}
        <p>
          The AI did not finish working out what this scene decides, so later scenes may not know
          about something new in it. The scene itself is complete.
        </p>
      {/if}
      {#if written.questions > 0}
        <p>
          It also wanted {written.questions === 1 ? 'something' : `${written.questions} things`} that
          disagrees with your story, and left it out.
        </p>
      {/if}
    </div>
    <div class="actions">
      {#if written.questions > 0}
        <button type="button" class="review-action" onclick={() => setToCheck(true)}>Decide</button>
      {/if}
      {#if shown.length > 0}
        <button type="button" class="review-action" onclick={showDetails}>Change something</button>
      {/if}
      <button type="button" class="review-action" onclick={closeJustWritten}>Close</button>
    </div>
  </section>
{/if}

<style>
  section {
    display: flex;
    flex-shrink: 0;
    align-items: flex-start;
    justify-content: space-between;
    gap: 8px 20px;
    max-height: 35%;
    padding: 8px 12px;
    overflow-y: auto;
    border-top: 1px solid var(--color-ai);
    background: var(--color-bg-secondary);
    font-size: 0.85rem;
  }

  .text {
    display: grid;
    gap: 3px;
    max-width: 75ch;
  }

  p,
  ul {
    margin: 0;
  }

  ul {
    padding-left: 18px;
    list-style: disc;
  }

  .more,
  p + p {
    color: var(--color-text-secondary);
  }

  .actions {
    display: flex;
    flex-shrink: 0;
    gap: 6px;
  }
</style>
