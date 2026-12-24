<script lang="ts">
  import './review.css';
  import SceneLink from './SceneLink.svelte';
  import StatementEditor from './StatementEditor.svelte';
  import TouchedScenes from './TouchedScenes.svelte';
  import { answersTo, newSide, whoSays } from './questionText.js';
  import type { StoryQuestion } from '$lib/storyReviewTypes.js';
  import { answerQuestion, changeStatement, type Outcome } from '$lib/stores/toCheck.svelte.js';

  let { question }: { question: StoryQuestion } = $props();

  const id = $props.id();
  let busy = $state(false);
  let changing = $state(false);
  let error = $state<string | null>(null);
  let other: HTMLButtonElement | undefined = $state();
  let answers = $derived(answersTo(question));
  let { wants, established } = $derived(question);
  /** Someone is alive or dead: the two sides leave nothing else to choose. */
  let nothingElse = $derived(wants.edit.kind === 'life' && question.still_established);

  async function settle(work: Promise<Outcome>): Promise<string | null> {
    busy = true;
    error = null;
    const outcome = await work;
    busy = false;
    if (outcome.ok || outcome.stale) {
      changing = false;
      return null;
    }
    return outcome.message;
  }

  async function answer(accept: boolean) {
    error = await settle(answerQuestion(question, accept));
  }
</script>

<article aria-labelledby="{id}-title">
  <div class="side new">
    <p class="who">{newSide(question)}</p>
    <h4 id="{id}-title" tabindex="-1">{wants.says}</h4>
    {#if wants.origin.type === 'line'}<blockquote>{wants.origin.text}</blockquote>{/if}
    {#if wants.scene}<p class="where">in <SceneLink scene={wants.scene} /></p>{/if}
  </div>

  {#if established && question.still_established}
    <div class="side">
      <p class="who">But the story has</p>
      <p class="says">{established.says}</p>
      {#if established.origin.type === 'line'}
        <blockquote>{established.origin.text}</blockquote>
      {/if}
      <p class="where">
        {whoSays(established)}{#if established.scene}&nbsp;in <SceneLink
            scene={established.scene}
          />{:else}, and it holds from the start{/if}
      </p>
    </div>
  {:else}
    <p class="review-hint">
      What this disagreed with has changed since. Decide whether the story should have it.
    </p>
  {/if}

  {#if error}<p class="review-error" role="alert">{error}</p>{/if}

  <div class="answers">
    <button
      type="button"
      class="review-action"
      aria-disabled={busy || undefined}
      aria-describedby="{id}-keep"
      onclick={() => busy || void answer(false)}>{answers.keep.label}</button
    >
    <p class="review-hint" id="{id}-keep">{answers.keep.effect}</p>
    <button
      type="button"
      class="review-action"
      aria-disabled={busy || undefined}
      aria-describedby="{id}-use"
      onclick={() => busy || void answer(true)}>{answers.use.label}</button
    >
    <p class="review-hint" id="{id}-use">{answers.use.effect}</p>
    {#if changing}
      <StatementEditor
        statement={wants}
        {busy}
        onsave={(value) => settle(changeStatement(wants, value))}
        oncancel={() => {
          changing = false;
          setTimeout(() => other?.focus());
        }}
      />
    {:else if !nothingElse}
      <button
        type="button"
        class="review-action"
        bind:this={other}
        aria-disabled={busy || undefined}
        onclick={() => (changing = true)}>Neither, it is something else</button
      >
    {/if}
  </div>

  <div class="touched">
    <h5>If you change the story</h5>
    <TouchedScenes
      scenes={question.scenes}
      none="No other scene that is already written depends on this."
    />
  </div>
</article>

<style>
  article {
    display: grid;
    gap: 12px;
    padding: 14px;
    border-bottom: 1px solid var(--color-border-default);
  }

  .side {
    display: grid;
    gap: 3px;
    padding-left: 10px;
    border-left: 2px solid var(--color-border-default);
  }

  .side.new {
    border-left-color: var(--color-warning);
  }

  p,
  h4,
  h5,
  blockquote {
    margin: 0;
  }

  .who,
  .where {
    color: var(--color-text-secondary);
    font-size: 0.8rem;
  }

  h4,
  .says {
    font-size: 0.95rem;
    font-weight: 600;
    overflow-wrap: anywhere;
  }

  blockquote {
    font-family: 'Courier Prime', 'Courier New', monospace;
    font-size: 0.85rem;
    overflow-wrap: anywhere;
  }

  .answers {
    display: grid;
    justify-items: start;
    gap: 4px;
  }

  .answers :global(form) {
    width: 100%;
    margin-top: 4px;
  }

  .answers p {
    margin-bottom: 6px;
  }

  .touched {
    display: grid;
    gap: 4px;
  }

  h5 {
    color: var(--color-text-secondary);
    font-size: 0.8rem;
    font-weight: 400;
  }
</style>
