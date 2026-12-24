<script lang="ts">
  import BeatEditor from './BeatEditor.svelte';
  import ScriptFactReconciliation from './ScriptFactReconciliation.svelte';
  import ScriptImpactNotice from './ScriptImpactNotice.svelte';
  import ScriptImpactReview from './ScriptImpactReview.svelte';
  import { editorState } from '$lib/stores/editor.svelte.js';
  import {
    MAIN_SCRIPT_DOCUMENT_ID,
    getCachedScriptDocumentProjection,
  } from '$lib/stores/scriptDocumentProjection.svelte.js';

  let segment = $derived(
    getCachedScriptDocumentProjection({
      document_id: MAIN_SCRIPT_DOCUMENT_ID,
    })?.payload.segments.find(
      (item) =>
        item.segment.source_node_id === editorState.selectedNodeId && item.blocks.length > 0,
    ),
  );
</script>

<div class="scene-details">
  <BeatEditor />
  {#if segment}
    {#if segment.impact}<ScriptImpactNotice impact={segment.impact} />{/if}
    <details>
      <summary>Story changes and facts</summary>
      <ScriptImpactReview documentId={MAIN_SCRIPT_DOCUMENT_ID} {segment} />
      <ScriptFactReconciliation documentId={MAIN_SCRIPT_DOCUMENT_ID} {segment} />
    </details>
  {/if}
</div>

<style>
  .scene-details {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 12px;
    min-height: 0;
    padding: 12px 14px 24px;
    overflow-y: auto;
  }

  summary {
    color: var(--color-text-secondary);
    cursor: pointer;
    font-size: 0.85rem;
  }
</style>
