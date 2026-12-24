<script lang="ts">
  import { pageActions, pages } from '$lib/pages/pageSession.svelte.js';
  import { setWorkspaceMode, workspaceModeState } from '$lib/stores/workspaceMode.svelte.js';
  import { sceneAuthor } from '$lib/pages/scriptScenes.js';
  import { tick } from 'svelte';

  async function open(nodeId: string) {
    if (workspaceModeState.mode === 'graph') {
      setWorkspaceMode('script');
      await tick();
    }
    pageActions.goTo(nodeId);
  }
</script>

<nav aria-label="Scenes">
  <ol>
    {#each pages.scenes as scene (scene.nodeId)}
      <li>
        <button
          type="button"
          class:unwritten={!scene.written}
          aria-current={scene.nodeId === pages.sceneId ? 'location' : undefined}
          onclick={() => void open(scene.nodeId)}
        >
          <span class="title">{scene.title}</span>
          <span class="detail" class:ai={scene.hasAiText}>{sceneAuthor(scene)}</span>
          <span class="page">p. {scene.page}</span>
        </button>
      </li>
    {/each}
  </ol>
  <button type="button" class="new" title="Ctrl+Enter" onclick={pageActions.newScene}
    >New scene after this one</button
  >
</nav>

<style>
  nav {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
    overflow-y: auto;
  }

  ol {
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

  .new {
    margin: 4px 12px 12px;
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
