<script lang="ts">
  import './review.css';
  import type { ScriptImpactCause } from '$lib/scriptTypes.js';
  import { nearbyScenesChanged, whatChanged } from '../editor/scriptImpactNotice.js';
  import { isWriting } from '$lib/stores/editor.svelte.js';
  import { generateScene } from '$lib/stores/generation.js';
  import { keepScene, sceneOfInput, type ChangedScene } from '$lib/stores/toCheck.svelte.js';

  let {
    scene,
    explain = true,
  }: {
    scene: ChangedScene;
    /** Say what writing it again does. A list of scenes says so once. */
    explain?: boolean;
  } = $props();

  let busy = $state(false);
  let error = $state<string | null>(null);
  /** The button stays reachable, so that the keyboard keeps its place. */
  let blocked = $derived(busy || isWriting());
  let story = $derived(scene.impact.story ?? []);
  /** One line for each thing that changed, whatever number of its lines did. */
  let causes = $derived(
    scene.impact.causes
      .map((cause) => ({
        text: whatChanged(cause, sceneOfInput(cause)),
        was: before(cause),
        nearby: nearbyScenesChanged(cause) ? cause.input_excerpt : null,
      }))
      .filter((cause, _, all) => {
        const same = all.filter(({ text }) => text === cause.text);
        return cause === (same.find(({ was }) => was) ?? same[0]);
      }),
  );

  /** Only words that are short enough to show the difference, and not the start of a scene. */
  function before({ reason, input_excerpt: words }: ScriptImpactCause): string | null {
    if (reason === 'context_changed' || !words) return null;
    return words.length >= 120 || words.trim().includes('\n') ? null : words.trim();
  }

  async function keep() {
    busy = true;
    const outcome = await keepScene(scene);
    busy = false;
    error = outcome.ok ? null : outcome.message;
  }
</script>

<ul>
  {#each story as { was, now } (`${was} ${now}`)}
    <li>
      {#if was && now}
        <s>{was}</s><span class="now">{now}</span>
      {:else if was}
        <s>{was}</s><span class="note">The story no longer has this.</span>
      {:else}
        <span class="now">{now}</span><span class="note">The scene was written before this.</span>
      {/if}
    </li>
  {/each}
  {#each causes as { text, was, nearby } (text)}
    <li>
      {text}
      {#if was}<span class="note">It was: <q>{was}</q></span>{/if}
      {#if nearby}<span class="note">{nearby}</span>{/if}
    </li>
  {/each}
</ul>
{#if error}<p class="review-error" role="alert">{error}</p>{/if}
<div class="actions">
  <button
    type="button"
    class="review-action"
    aria-disabled={blocked || undefined}
    onclick={() => blocked || void generateScene(scene.segment.source_node_id ?? '')}
    >Write it again</button
  >
  <button
    type="button"
    class="review-action"
    aria-disabled={busy || undefined}
    onclick={() => busy || void keep()}>It still fits</button
  >
</div>
{#if explain}
  <p class="review-hint">Writing it again keeps your own lines and replaces the AI’s.</p>
{/if}

<style>
  ul {
    display: grid;
    gap: 8px;
    margin: 0;
    padding: 0;
    list-style: none;
    font-size: 0.85rem;
  }

  li {
    display: grid;
    gap: 1px;
    overflow-wrap: anywhere;
  }

  s,
  .note {
    color: var(--color-text-secondary);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
</style>
