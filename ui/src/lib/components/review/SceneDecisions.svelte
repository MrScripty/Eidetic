<script lang="ts">
  import { tick } from 'svelte';
  import './review.css';
  import SceneLink from './SceneLink.svelte';
  import StatementEditor from './StatementEditor.svelte';
  import TouchedScenes from './TouchedScenes.svelte';
  import { getTouchedScenes } from '$lib/storyReviewApi.js';
  import type { StoryStatement, StoryTouchedScene } from '$lib/storyReviewTypes.js';
  import { sceneDecisions, showDecisions } from '$lib/stores/sceneDecisions.svelte.js';
  import {
    changeStatement,
    messageOf,
    removeStatement,
    type Outcome,
  } from '$lib/stores/toCheck.svelte.js';

  let { nodeId }: { nodeId: string } = $props();

  let open = $state<{ fact: number; doing: 'change' | 'remove' } | null>(null);
  let touched = $state<StoryTouchedScene[] | null>(null);
  let busy = $state(false);
  let error = $state<string | null>(null);
  let root: HTMLElement | undefined = $state();
  let statements = $derived(sceneDecisions.nodeId === nodeId ? sceneDecisions.statements : []);

  $effect(() => {
    open = null;
    error = null;
    void showDecisions(nodeId);
  });

  async function begin(statement: StoryStatement, doing: 'change' | 'remove') {
    open = { fact: statement.fact, doing };
    touched = null;
    error = null;
    if (doing === 'remove') {
      await tick();
      root?.querySelector<HTMLElement>('[data-remove]')?.focus();
    }
    try {
      const scenes = await getTouchedScenes(statement.fact);
      if (open?.fact === statement.fact) touched = scenes;
    } catch (failure) {
      if (open?.fact === statement.fact) error = messageOf(failure);
    }
  }

  async function close(fact: number) {
    open = null;
    await tick();
    const back = root?.querySelector<HTMLElement>(`[data-change="${fact}"]`);
    (back ?? root?.querySelector<HTMLElement>('h3'))?.focus();
  }

  async function finish(statement: StoryStatement, work: Promise<Outcome>): Promise<string | null> {
    busy = true;
    error = null;
    const outcome = await work;
    await showDecisions(nodeId);
    busy = false;
    if (!outcome.ok && !outcome.stale) return outcome.message;
    await close(statement.fact);
    if (!outcome.ok) error = outcome.message;
    return null;
  }
</script>

<section aria-labelledby="decided-title" bind:this={root}>
  <h3 id="decided-title" tabindex="-1">What later scenes take from this one</h3>
  {#if error}<p class="review-error" role="alert">{error}</p>{/if}
  {#if sceneDecisions.error}
    <p class="review-error" role="alert">This could not be read. {sceneDecisions.error}</p>
    <button type="button" class="review-action" onclick={() => void showDecisions(nodeId)}
      >Read it again</button
    >
  {:else if !sceneDecisions.loaded}
    <p class="review-hint">Reading</p>
  {:else if statements.length === 0}
    <p class="review-hint">
      Nothing yet. When the AI writes this scene, what it decides about people, places and things is
      listed here for you to correct.
    </p>
  {:else}
    <ul>
      {#each statements as statement (statement.fact)}
        <li>
          <p class="says">
            {statement.says}
            <span>{statement.origin.type === 'ai' ? 'decided by the AI' : 'decided by you'}</span>
          </p>
          {#if open?.fact === statement.fact}
            {#if open.doing === 'change'}
              <StatementEditor
                {statement}
                {busy}
                onsave={(value) => finish(statement, changeStatement(statement, value))}
                oncancel={() => void close(statement.fact)}
              />
            {:else}
              <div class="actions">
                <button
                  type="button"
                  class="review-action"
                  data-remove
                  disabled={busy}
                  onclick={async () => {
                    error = await finish(statement, removeStatement(statement));
                  }}>Remove it from the story</button
                >
                <button
                  type="button"
                  class="review-action"
                  disabled={busy}
                  onclick={() => void close(statement.fact)}>Cancel</button
                >
              </div>
            {/if}
            {#if touched === null}
              <p class="review-hint">Looking for scenes this affects</p>
            {:else}
              {#if touched.length > 0}
                <p class="review-hint">These scenes will be listed to check:</p>
              {/if}
              <TouchedScenes scenes={touched} none="No other written scene depends on this." />
            {/if}
          {:else}
            <div class="actions">
              <button
                type="button"
                class="review-action"
                data-change={statement.fact}
                aria-label="Change: {statement.says}"
                onclick={() => void begin(statement, 'change')}>Change</button
              >
              <button
                type="button"
                class="review-action"
                aria-label="Remove: {statement.says}"
                onclick={() => void begin(statement, 'remove')}>Remove</button
              >
              {#if statement.scene && statement.scene.node_id !== nodeId}
                <span class="from">from <SceneLink scene={statement.scene} /></span>
              {/if}
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  section {
    display: grid;
    gap: 8px;
  }

  h3 {
    margin: 0;
    font-size: 0.9rem;
    font-weight: 600;
  }

  ul {
    display: grid;
    gap: 12px;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: grid;
    gap: 6px;
  }

  .says {
    margin: 0;
    font-size: 0.9rem;
    overflow-wrap: anywhere;
  }

  .says span,
  .from {
    color: var(--color-text-secondary);
    font-size: 0.8rem;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
</style>
