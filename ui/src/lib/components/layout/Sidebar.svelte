<script lang="ts">
  import { storyArcProjectionState } from '$lib/stores/storyArcProjection.svelte.js';
  import { workspaceLayout, type SidebarTab } from '$lib/stores/workspaceLayout.svelte.js';
  import { PANEL } from '$lib/timelineTypes.js';
  import SceneList from '../pages/SceneList.svelte';
  import ArcList from '../sidebar/ArcList.svelte';
  import ArcDetail from '../sidebar/ArcDetail.svelte';
  import StoryBibleTab from '../sidebar/bible/StoryBibleTab.svelte';
  import AiConfigPanel from '../sidebar/AiConfigPanel.svelte';
  import ReferencePanel from '../sidebar/ReferencePanel.svelte';
  import ProgressionPanel from '../sidebar/ProgressionPanel.svelte';
  import ChangeReviewPanel from '../sidebar/ChangeReviewPanel.svelte';

  const tabs: { id: SidebarTab; label: string }[] = [
    { id: 'scenes', label: 'Scenes' },
    { id: 'bible', label: 'Bible' },
    { id: 'arcs', label: 'Arcs' },
    { id: 'review', label: 'Review' },
    { id: 'refs', label: 'Refs' },
    { id: 'ai', label: 'AI' },
  ];
  let activeTab = $derived(workspaceLayout.sidebarTab);
  let selectedArcId: string | null = $state(null);
  let showProgression = $state(false);
  let arcs = $derived(storyArcProjectionState.projection?.payload.arcs ?? []);

  function switchTab(tab: SidebarTab) {
    workspaceLayout.sidebarTab = tab;
    selectedArcId = null;
  }
</script>

<aside class="sidebar" style="width: {PANEL.SIDEBAR_WIDTH_PX}px">
  <div class="tabs" role="group" aria-label="Sidebar">
    {#each tabs as { id, label } (id)}
      <button
        type="button"
        class="tab"
        aria-pressed={activeTab === id}
        onclick={() => switchTab(id)}>{label}</button
      >
    {/each}
  </div>

  <div class="sidebar-content">
    {#if activeTab === 'scenes'}
      <SceneList />
    {:else if activeTab === 'arcs'}
      {#if showProgression}
        <ProgressionPanel />
        <button type="button" class="toggle-view" onclick={() => (showProgression = false)}
          >Back to Arcs</button
        >
      {:else if selectedArcId}
        {@const arc = arcs.find((a) => a.id === selectedArcId)}
        {#if arc}
          <ArcDetail {arc} onback={() => (selectedArcId = null)} />
        {:else}
          <ArcList onselect={(id) => (selectedArcId = id)} />
        {/if}
      {:else}
        <ArcList onselect={(id) => (selectedArcId = id)} />
        <button type="button" class="toggle-view" onclick={() => (showProgression = true)}
          >Analysis</button
        >
      {/if}
    {:else if activeTab === 'bible'}
      <StoryBibleTab />
    {:else if activeTab === 'review'}
      <ChangeReviewPanel />
    {:else if activeTab === 'ai'}
      <AiConfigPanel />
    {:else}
      <ReferencePanel />
    {/if}
  </div>
</aside>

<style>
  .sidebar {
    display: flex;
    flex-direction: column;
    background: var(--color-bg-secondary);
    border-right: 1px solid var(--color-border-default);
    flex-shrink: 0;
    overflow: hidden;
  }

  .tabs {
    display: flex;
    gap: 2px;
    padding: 6px 8px;
    border-bottom: 1px solid var(--color-border-default);
  }

  .tab {
    padding: 3px 7px;
    border: 0;
    border-radius: 4px;
    background: none;
    color: var(--color-text-secondary);
    cursor: pointer;
    font-size: 0.8rem;
  }

  .tab:hover {
    color: var(--color-text-primary);
  }

  .tab[aria-pressed='true'] {
    background: var(--color-bg-elevated);
    color: var(--color-text-primary);
  }

  .sidebar-content {
    flex: 1;
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  .toggle-view {
    margin: 4px 8px;
    padding: 4px 10px;
    font-size: 0.7rem;
    background: var(--color-bg-surface);
    border: 1px solid var(--color-border-default);
    border-radius: 4px;
    color: var(--color-text-secondary);
    cursor: pointer;
    align-self: flex-start;
  }

  .toggle-view:hover {
    background: var(--color-bg-hover);
  }
</style>
