<script lang="ts">
  import SceneLink from './SceneLink.svelte';
  import type { StoryTouchedScene } from '$lib/storyReviewTypes.js';

  let { scenes, none }: { scenes: StoryTouchedScene[]; none: string } = $props();
</script>

{#if scenes.length === 0}
  <p class="review-hint">{none}</p>
{:else}
  <ul>
    {#each scenes as { scene, reason } (scene.node_id)}
      <li>
        <SceneLink {scene} />
        <span
          >{reason.type === 'mentions'
            ? `has ${reason.name} in it`
            : 'was written with this in mind'}</span
        >
      </li>
    {/each}
  </ul>
{/if}

<style>
  ul {
    display: grid;
    gap: 4px;
    margin: 0;
    padding: 0;
    list-style: none;
    font-size: 0.85rem;
  }

  span {
    color: var(--color-text-secondary);
    font-size: 0.8rem;
  }
</style>
