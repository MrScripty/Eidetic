<script lang="ts">
  import { pageActions, pages } from '$lib/pages/pageSession.svelte.js';
  import { sceneAuthor } from '$lib/pages/scriptScenes.js';
  import { fillState, openFill } from '$lib/stores/fillRun.svelte.js';
  import { openScene, sceneMarks } from '$lib/stores/toCheck.svelte.js';

  let marks = $derived(sceneMarks());
  let unwritten = $derived(pages.scenes.some((scene) => !scene.written));
</script>

<nav aria-label="Scenes">
  <ol>
    {#each pages.scenes as scene (scene.nodeId)}
      <li>
        <button
          type="button"
          class:unwritten={!scene.written}
          aria-current={scene.nodeId === pages.sceneId ? 'location' : undefined}
          onclick={() => void openScene(scene.nodeId)}
        >
          <span class="title">{scene.title}</span>
          <span class="detail" class:ai={scene.hasAiText}>{sceneAuthor(scene)}</span>
          <span class="page">p. {scene.page}</span>
          {#if marks[scene.nodeId]}
            <span class="mark">{marks[scene.nodeId]}</span>
          {/if}
        </button>
      </li>
    {/each}
  </ol>
  <button type="button" class="new" title="Ctrl+Enter" onclick={pageActions.newScene}
    >New scene after this one</button
  >
  {#if unwritten || fillState.run?.state === 'running'}
    <button type="button" class="new" onclick={() => openFill(null)}
      >Write the missing scenes with AI</button
    >
  {/if}
</nav>

<style>
  nav {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
  }

  /* The buttons stay in reach however long the script is. */
  ol {
    flex: 0 1 auto;
    overflow-y: auto;
    margin: 0;
    padding: 6px 0;
    list-style: none;
  }

  li button {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: 0 8px;
    width: 100%;
    padding: 6px 12px;
    border: 0;
    border-left: 3px solid transparent;
    background: none;
    color: var(--color-text-primary);
    cursor: pointer;
    font: inherit;
    font-size: 0.85rem;
    line-height: 1.35;
    text-align: left;
  }

  li button:hover {
    --color-text-muted: var(--color-text-secondary);
    background: var(--color-bg-elevated);
  }

  li button[aria-current] {
    --color-text-muted: var(--color-text-secondary);
    border-left-color: var(--color-text-primary);
    background: var(--color-bg-elevated);
  }

  .title {
    grid-column: 1 / -1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .unwritten .title {
    color: var(--color-text-secondary);
  }

  .detail,
  .page {
    color: var(--color-text-muted);
    font-size: 0.75rem;
  }

  .detail.ai {
    color: var(--color-ai);
  }

  .mark {
    grid-column: 1 / -1;
    color: var(--color-warning);
    font-size: 0.75rem;
  }

  .new:last-child {
    margin-bottom: 12px;
  }

  .new {
    margin: 4px 12px 2px;
    padding: 4px 10px;
    border: 1px solid var(--color-border-default);
    border-radius: 4px;
    background: none;
    color: var(--color-text-primary);
    cursor: pointer;
    font: inherit;
    font-size: 0.85rem;
  }

  .new:hover {
    background: var(--color-bg-elevated);
  }
</style>
