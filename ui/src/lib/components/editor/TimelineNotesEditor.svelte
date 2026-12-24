<script lang="ts">
  import { untrack } from 'svelte';
  import type { SelectedNodeEditorNode } from '$lib/selectedNodeEditorTypes.js';
  import { getSessionTimelineNotesDraft } from '$lib/stores/timelineNotesSession.svelte.js';
  let { node }: { node: SelectedNodeEditorNode } = $props();
  const draft = $derived(getSessionTimelineNotesDraft(node));
  $effect(() => {
    const owner = draft;
    const read = node.notes_read;
    untrack(() => owner.observe(read));
  });
  const dirty = $derived(draft.state.base !== null && draft.state.notes !== draft.state.base.notes);
  const changed = $derived(
    draft.state.base !== null &&
      draft.state.current !== null &&
      (draft.state.base.notes !== draft.state.current.notes ||
        draft.state.base.revision_event_id !== draft.state.current.revision_event_id),
  );
</script>

<label class="section-label" for={`notes-${node.node_id}`}>Note: what happens here</label>
<textarea
  id={`notes-${node.node_id}`}
  class="notes-input"
  placeholder="Describe what happens in this {node.level.toLowerCase()}..."
  value={draft.state.base ? draft.state.notes : node.notes}
  oninput={(event) => {
    draft.state.notes = event.currentTarget.value;
    draft.state.saved = false;
  }}
  onblur={() => {
    if (dirty && !changed && !draft.state.uncertain && !draft.state.error) void draft.apply();
  }}
  disabled={node.locked || !draft.state.base || draft.state.busy || draft.state.uncertain}
></textarea>
<!-- One line that is always there, so saving never moves the controls below. -->
<p class="notes-status" role="status">
  {#if draft.state.busy}
    Saving
  {:else if draft.state.uncertain}
    The note may not be saved. Retry before you change it.
  {:else if dirty && node.locked}
    This clip is locked. Unlock it to save the note.
  {:else if dirty}
    Not saved yet. The note is saved when you leave this field.
  {:else if draft.state.saved}
    Saved
  {:else}
    Ctrl+I moves between the page and this note.
  {/if}
</p>
{#if draft.state.error}<p class="error-banner" role="alert">{draft.state.error}</p>{/if}
{#if changed}
  <p class="error-banner" role="alert">
    The saved note changed since you started this one. Yours is still here.
  </p>
  <details open>
    <summary>Saved note</summary>
    <pre>{draft.state.current?.notes}</pre>
  </details>
{/if}
{#if (changed && dirty) || draft.state.uncertain || draft.state.error}
  <div class="notes-actions">
    <button
      type="button"
      onclick={() => void draft.apply()}
      disabled={(node.locked && !draft.state.uncertain) ||
        draft.state.busy ||
        !draft.state.base ||
        (!draft.state.uncertain && (!dirty || changed))}
      >{draft.state.uncertain ? 'Retry this save' : 'Save note'}</button
    >
    <button
      type="button"
      onclick={() => void draft.reload()}
      disabled={draft.state.busy || draft.state.uncertain}>Use the saved note</button
    >
  </div>
{/if}

<style>
  .notes-actions {
    display: flex;
    gap: 0.5rem;
    flex-wrap: wrap;
  }
  .notes-status {
    margin: 4px 0 0;
    font-size: 0.8rem;
    color: var(--color-text-secondary);
  }
  button {
    font-size: 0.75rem;
    padding: 3px 10px;
    border: 1px solid var(--color-border-default);
    border-radius: 6px;
    background: var(--color-bg-surface);
    color: var(--color-text-secondary);
    cursor: pointer;
  }
  button:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
  pre {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>
