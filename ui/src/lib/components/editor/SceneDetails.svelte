<script lang="ts">
  import BeatEditor from './BeatEditor.svelte';
  import ScriptFactReconciliation from './ScriptFactReconciliation.svelte';
  import ScriptImpactReview from './ScriptImpactReview.svelte';
  import SceneDecisions from '../review/SceneDecisions.svelte';
  import SceneFitNotice from '../review/SceneFitNotice.svelte';
  import '../review/review.css';
  import { changedScenes, pageSceneOf, toCheckState } from '$lib/stores/toCheck.svelte.js';
  import { setToCheck } from '$lib/stores/workspaceLayout.svelte.js';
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
  let changed = $derived(
    changedScenes().find((item) => item.segment.source_node_id === editorState.selectedNodeId),
  );
  let isScene = $derived(
    editorState.selectedLevel === 'Scene' || editorState.selectedLevel === 'Beat',
  );
  /** Questions this scene raised, or that disagree with something in it. */
  let questions = $derived(
    editorState.selectedNodeId === null
      ? 0
      : toCheckState.questions.filter(({ wants, established }) =>
          [wants.scene, established?.scene].some(
            (scene) =>
              scene &&
              (scene.node_id === editorState.selectedNodeId ||
                pageSceneOf(scene.node_id) === editorState.selectedNodeId),
          ),
        ).length,
  );
</script>

<div class="scene-details">
  <BeatEditor>
    {#if questions > 0}
      <div class="notice">
        <p>
          {questions === 1 ? 'Something here disagrees' : `${questions} things here disagree`} with the
          rest of the story.
        </p>
        <button type="button" class="review-action" onclick={() => setToCheck(true)}
          >Decide which is right</button
        >
      </div>
    {/if}
    {#if changed}
      <section class="notice" aria-label="Screenplay needs review">
        <h3>This scene may no longer fit</h3>
        <SceneFitNotice scene={changed} />
      </section>
    {/if}
    {#if isScene && editorState.selectedNodeId}<SceneDecisions
        nodeId={editorState.selectedNodeId}
      />{/if}
  </BeatEditor>
  {#if segment}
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

  .notice {
    display: grid;
    justify-items: start;
    gap: 8px;
    padding: 10px 12px;
    border-left: 2px solid var(--color-warning);
    background: var(--color-bg-primary);
    font-size: 0.85rem;
  }

  .notice p,
  .notice h3 {
    margin: 0;
  }

  .notice h3 {
    font-size: 0.9rem;
    font-weight: 600;
  }

  summary {
    color: var(--color-text-secondary);
    cursor: pointer;
    font-size: 0.85rem;
  }
</style>
