<script lang="ts">
  import ScriptPages from '../pages/ScriptPages.svelte';
  import type { WorkspaceMode } from '$lib/stores/workspaceMode.svelte.js';
  import GraphWorkspacePanel from './GraphWorkspacePanel.svelte';

  let { workspaceMode }: { workspaceMode: WorkspaceMode } = $props();
</script>

<main class="workspace">
  {#if workspaceMode !== 'graph'}
    <div class="pane"><ScriptPages /></div>
  {/if}
  {#if workspaceMode !== 'script'}
    <div class="pane graph"><GraphWorkspacePanel /></div>
  {/if}
</main>

<style>
  .workspace {
    display: flex;
    flex: 1;
    min-width: 0;
    min-height: 0;
  }

  .pane {
    display: flex;
    flex: 1 1 0;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
  }

  .graph {
    background: var(--color-bg-secondary);
  }

  .pane + .graph {
    border-left: 1px solid var(--color-border-default);
  }
</style>
