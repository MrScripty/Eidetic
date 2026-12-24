<script lang="ts">
  import type { StoryNode } from '$lib/timelineTypes.js';

  let {
    node,
    statusLabel,
    childLevelName,
    ontogglelock,
    onaddchild,
    creatingChild = false,
  }: {
    node: StoryNode;
    statusLabel: string;
    childLevelName: string | null;
    ontogglelock: () => void;
    onaddchild: () => void;
    creatingChild?: boolean;
  } = $props();
</script>

<div class="editor-header">
  <h2 class="clip-title">{node.name}</h2>
  <p class="clip-status">{node.level}. {statusLabel}</p>
  <button type="button" class="quiet-button" aria-pressed={node.locked} onclick={ontogglelock}>
    {node.locked ? 'Unlock clip' : 'Lock clip'}
  </button>
  {#if childLevelName}
    <button type="button" class="quiet-button" onclick={onaddchild} disabled={creatingChild}>
      {creatingChild ? 'Adding' : `Add ${childLevelName.toLowerCase()}`}
    </button>
  {/if}
</div>
