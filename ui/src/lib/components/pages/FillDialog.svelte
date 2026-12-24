<script lang="ts">
  import { untrack } from 'svelte';
  import '../review/review.css';
  import SceneLink from '../review/SceneLink.svelte';
  import { previewFill } from '$lib/api.js';
  import type { FillPreview } from '$lib/fillTypes.js';
  import { adviceFor, type GenerationProblem } from '$lib/generationProblem.js';
  import { savePages } from '$lib/pages/pageSession.svelte.js';
  import { isWriting } from '$lib/stores/editor.svelte.js';
  import {
    beginFill,
    closeFill,
    endFill,
    fillCounts,
    fillState,
  } from '$lib/stores/fillRun.svelte.js';
  import { messageOf } from '$lib/stores/toCheck.svelte.js';
  import { getCachedTimelineRenderProjection } from '$lib/stores/timelineRenderProjection.svelte.js';
  import { fillAction, fillSummary, itemStatus, scenes } from './fillText.js';

  let dialog: HTMLDialogElement | undefined = $state();
  let within = $state(untrack(() => fillState.dialog?.within ?? null));
  // The last run stays on view until the writer asks for a new one.
  let showRun = $state(untrack(() => fillState.shown && fillState.run !== null));
  let aroundMyLines = $state(false);
  let preview = $state<FillPreview | null>(null);
  let readError = $state<string | null>(null);
  let problem = $state<GenerationProblem | null>(null);
  let starting = $state(false);
  let latestRead = 0;

  let run = $derived(showRun ? fillState.run : null);
  let running = $derived(run?.state === 'running');
  let counts = $derived(run && fillCounts(run));
  let count = $derived(
    preview ? preview.ready.length + (aroundMyLines ? preview.with_my_lines.length : 0) : 0,
  );
  // One scene has its own button. The premise is the whole story.
  let parts = $derived(
    (getCachedTimelineRenderProjection()?.payload.clips ?? [])
      .filter(({ level, node_id }) => level === 'Act' || level === 'Sequence' || node_id === within)
      .sort((left, right) => left.start_ms - right.start_ms || right.end_ms - left.end_ms),
  );
  const INDENT = { Premise: 0, Act: 0, Sequence: 1, Scene: 2, Beat: 3 } as const;

  $effect(() => dialog?.showModal());

  $effect(() => {
    if (!showRun) void read(within);
  });

  async function read(part: string | null) {
    const request = ++latestRead;
    preview = null;
    readError = null;
    try {
      // A line typed a moment ago counts as something to go on.
      await savePages();
      const found = await previewFill(part);
      if (request === latestRead) preview = found;
    } catch (error) {
      if (request === latestRead) readError = messageOf(error);
    }
  }

  async function start() {
    starting = true;
    problem = await beginFill({ within, around_my_lines: aroundMyLines });
    starting = false;
    if (!problem) dialog?.close();
  }
</script>

<dialog
  bind:this={dialog}
  aria-labelledby="fill-title"
  onclose={closeFill}
  onclick={(event) => {
    // Going to a scene leaves the dialog.
    if ((event.target as HTMLElement).closest('.review-link')) dialog?.close();
  }}
>
  <h2 id="fill-title">Write the missing scenes</h2>

  {#if run && counts}
    <p role="status">
      {running ? `${counts.written} of ${counts.total} written` : fillSummary(run)}
    </p>
    <ul class="list">
      {#each run.items as item (item.scene.node_id)}
        <li data-state={item.state}>
          <SceneLink scene={item.scene} />
          <span>{itemStatus(item, run)}</span>
        </li>
      {/each}
    </ul>
    <div class="actions">
      {#if running}
        <button
          type="button"
          class="review-action"
          disabled={fillState.stopping}
          onclick={() => void endFill()}
          >{fillState.stopping ? 'Stopping' : 'Stop, and keep what is written'}</button
        >
        <button type="button" class="review-action" onclick={() => dialog?.close()}
          >Keep writing in the background</button
        >
      {:else}
        <button type="button" class="review-action" onclick={() => (showRun = false)}
          >Write what is still missing</button
        >
        <button type="button" class="review-action" onclick={() => dialog?.close()}>Close</button>
      {/if}
    </div>
  {:else}
    <p>
      The AI writes them one after another in the order of the story, so each scene knows what
      happened before it. You can keep working, and stop whenever you like.
    </p>
    <label for="fill-part">Where</label>
    <select id="fill-part" bind:value={within}>
      <option value={null}>The whole story</option>
      {#each parts as part (part.node_id)}
        <option value={part.node_id}
          >{'\u00a0\u00a0\u00a0'.repeat(INDENT[part.level])}{part.name}</option
        >
      {/each}
    </select>

    <div class="found" aria-busy={preview === null && readError === null}>
      {#if readError}
        <p class="review-error" role="alert">{readError}</p>
        <button type="button" class="review-action" onclick={() => void read(within)}
          >Try again</button
        >
      {:else if !preview}
        <p class="review-hint">Looking for scenes to write</p>
      {:else}
        {#if preview.ready.length > 0}
          <p>
            <strong>{scenes(preview.ready.length)}</strong>
            {preview.ready.length === 1 ? 'has a note' : 'have a note'} and no text yet.
          </p>
        {:else}
          <p>No unwritten scene here has a note to write from.</p>
        {/if}
        {#if preview.with_my_lines.length > 0}
          <label class="check">
            <input type="checkbox" bind:checked={aroundMyLines} />
            <span
              >Also write around my lines in the {scenes(preview.with_my_lines.length)} I started. Your
              lines stay word for word.</span
            >
          </label>
        {/if}
        {#each [{ list: preview.nothing_to_go_on, title: 'with nothing to go on', advice: 'Give each a note or a first line, and it can be written too.' }, { list: preview.locked, title: 'locked', advice: 'Unlock them in the scene details to have them written.' }] as { list, title, advice } (title)}
          {#if list.length > 0}
            <details>
              <summary>{scenes(list.length)} {title}</summary>
              <p class="review-hint">{advice}</p>
              <ul class="list">
                {#each list as scene (scene.node_id)}<li><SceneLink {scene} /></li>{/each}
              </ul>
            </details>
          {/if}
        {/each}
      {/if}
    </div>

    {#if problem}
      {@const advice = adviceFor(problem)}
      <p class="review-error" role="alert"><strong>{advice.title}.</strong> {advice.text}</p>
    {/if}
    <div class="actions">
      <button type="button" class="review-action" onclick={() => dialog?.close()}>Cancel</button>
      <button
        type="button"
        class="review-action start"
        disabled={count === 0 || starting || isWriting()}
        onclick={() => void start()}
        >{starting
          ? 'Starting'
          : preview
            ? fillAction(preview, aroundMyLines)
            : 'Write the scenes'}</button
      >
    </div>
  {/if}
</dialog>

<style>
  dialog {
    width: min(520px, calc(100vw - 48px));
    max-height: calc(100vh - 64px);
    margin: auto;
    padding: 20px 24px;
    overflow-y: auto;
    border: 1px solid var(--color-border-default);
    border-radius: 8px;
    background: var(--color-bg-secondary);
    color: var(--color-text-primary);
    font-size: 0.9rem;
  }

  dialog[open] {
    display: flex;
    flex-direction: column;
    gap: 10px;
    height: fit-content;
  }

  dialog::backdrop {
    background: var(--color-shadow-medium);
  }

  h2,
  p,
  ul {
    margin: 0;
  }

  h2 {
    font-size: 1.05rem;
    font-weight: 600;
  }

  label[for] {
    color: var(--color-text-secondary);
    font-size: 0.8rem;
  }

  select {
    padding: 6px 8px;
    border: 1px solid var(--color-border-default);
    border-radius: 4px;
    background: var(--color-bg-primary);
    color: var(--color-text-primary);
    font: inherit;
  }

  .found {
    display: grid;
    justify-items: start;
    gap: 10px;
    min-height: 72px;
    padding: 4px 0;
  }

  .check {
    display: flex;
    gap: 8px;
    align-items: baseline;
  }

  summary {
    color: var(--color-text-secondary);
    cursor: pointer;
  }

  .list {
    display: grid;
    gap: 4px;
    max-height: 300px;
    padding: 4px 0;
    overflow-y: auto;
    list-style: none;
  }

  .list li {
    display: grid;
  }

  .list span {
    color: var(--color-text-secondary);
    font-size: 0.8rem;
  }

  [data-state='writing'] span {
    color: var(--color-ai);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 6px;
  }

  .start:not(:disabled) {
    border-color: var(--color-ai);
    color: var(--color-ai);
    font-weight: 600;
  }
</style>
