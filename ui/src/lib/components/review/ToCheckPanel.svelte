<script lang="ts">
  import './review.css';
  import QuestionCard from './QuestionCard.svelte';
  import SceneFitNotice from './SceneFitNotice.svelte';
  import SceneLink from './SceneLink.svelte';
  import {
    changedScenes,
    refreshStoryQuestions,
    toCheckState,
  } from '$lib/stores/toCheck.svelte.js';
  import { setToCheck } from '$lib/stores/workspaceLayout.svelte.js';

  let panel: HTMLElement | undefined = $state();
  let questions = $derived(toCheckState.questions);
  let scenes = $derived(changedScenes());

  let ids = $derived([
    ...questions.map((question) => `question.${question.wants.fact}`),
    ...scenes.map((scene) => scene.segment.id),
  ]);
  /** The item the keyboard is in. */
  let last: { id: string; index: number } | null = null;

  function remember(event: FocusEvent) {
    const items = [...(panel?.querySelectorAll<HTMLElement>('[data-item]') ?? [])];
    const index = items.findIndex((item) => item.contains(event.target as Node));
    const id = items[index]?.dataset.item;
    last = id === undefined ? null : { id, index };
  }

  function focusItem(index: number) {
    const items = panel?.querySelectorAll<HTMLElement>('article h4');
    (items?.[Math.min(index, items.length - 1)] ?? panel?.querySelector('h2'))?.focus();
  }

  /** A settled item goes away, and the keyboard moves on to what is there now. */
  $effect(() => {
    const present = ids;
    if (last === null || present.includes(last.id)) return;
    const { index } = last;
    last = null;
    // Leave the writer alone if they went on to something else.
    if (document.activeElement === document.body) focusItem(index);
  });
</script>

<section class="to-check" aria-labelledby="to-check-title" bind:this={panel} onfocusin={remember}>
  <header>
    <h2 id="to-check-title" tabindex="-1">To check</h2>
    <button type="button" class="review-action" onclick={() => setToCheck(false)}>Close</button>
  </header>
  <p class="message" role="status">{toCheckState.message ?? ''}</p>

  {#if toCheckState.error}
    <div class="empty">
      <p class="review-error" role="alert">
        The questions could not be read. {toCheckState.error}
      </p>
      <button type="button" class="review-action" onclick={() => void refreshStoryQuestions()}
        >Read them again</button
      >
    </div>
  {:else if !toCheckState.loaded}
    <p class="empty">Looking through the story</p>
  {:else if questions.length === 0 && scenes.length === 0}
    <p class="empty">
      Nothing needs you. When the AI wants something that disagrees with your story, or a change of
      yours leaves a written scene out of step, it is listed here.
    </p>
  {/if}

  {#if questions.length > 0}
    <h3>Which one is right?</h3>
    {#each questions as question (question.wants.fact)}
      <div data-item="question.{question.wants.fact}"><QuestionCard {question} /></div>
    {/each}
  {/if}

  {#if scenes.length > 0}
    <h3>Scenes that may no longer fit</h3>
    <p class="review-hint intro">Writing one again keeps your own lines and replaces the AI’s.</p>
    {#each scenes as scene (scene.segment.id)}
      <article data-item={scene.segment.id}>
        <h4 tabindex="-1">
          <SceneLink scene={{ node_id: scene.segment.source_node_id ?? '', title: 'This scene' }} />
        </h4>
        <SceneFitNotice {scene} explain={false} />
      </article>
    {/each}
  {/if}
</section>

<style>
  .to-check {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }

  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 12px 14px 0;
  }

  h2,
  h3,
  h4 {
    margin: 0;
    font-weight: 600;
  }

  h2 {
    font-size: 1.05rem;
  }

  h3 {
    padding: 14px 14px 0;
    font-size: 0.95rem;
  }

  h4 {
    font-size: 0.9rem;
  }

  h2:focus-visible {
    outline-offset: 3px;
  }

  .message {
    margin: 0;
    padding: 4px 14px 0;
    color: var(--color-text-secondary);
    font-size: 0.85rem;
  }

  .intro {
    padding: 2px 14px 0;
  }

  .message:empty {
    padding: 0;
  }

  .empty {
    display: grid;
    justify-items: start;
    gap: 8px;
    margin: 0;
    padding: 10px 14px;
    color: var(--color-text-secondary);
    font-size: 0.9rem;
  }

  article {
    display: grid;
    gap: 10px;
    padding: 12px 14px 14px;
    border-bottom: 1px solid var(--color-border-default);
  }
</style>
