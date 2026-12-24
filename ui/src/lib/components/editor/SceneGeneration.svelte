<script lang="ts">
  import '../review/review.css';
  import { adviceFor, type GenerationProblem, type NextStep } from '$lib/generationProblem.js';

  let {
    hasSomethingToGoOn,
    level,
    locked,
    generating,
    busyElsewhere,
    tokenCount,
    problem,
    ongenerate,
    onnext,
  }: {
    /** A note, or a line of the writer's own. */
    hasSomethingToGoOn: boolean;
    level: string;
    locked: boolean;
    generating: boolean;
    busyElsewhere: boolean;
    tokenCount: number;
    problem: GenerationProblem | null;
    ongenerate: () => void;
    /** Take the writer to where the problem can be solved. */
    onnext: (step: NextStep) => void;
  } = $props();

  let advice = $derived(problem && !generating ? adviceFor(problem) : null);
  let explanation = $derived(
    locked
      ? `This ${level} is locked. Unlock it to let the AI write here.`
      : !hasSomethingToGoOn
        ? `Write one line on the page, or a note about what happens. The AI writes the rest of the ${level} from it.`
        : busyElsewhere
          ? 'The AI is writing another scene.'
          : 'Your own lines are kept word for word. AI writing appears in blue.',
  );
  const NEXT = {
    write_note: 'Write a note',
    unlock: 'Unlock it',
    ai_settings: 'Open the AI settings',
  } as const;
</script>

{#if advice}
  <div class="review-error" role="alert">
    <strong>{advice.title}</strong>
    <p>{advice.text}</p>
    {#if advice.next && advice.next !== 'again'}
      {@const step = advice.next}
      <button type="button" class="review-action" onclick={() => onnext(step)}>{NEXT[step]}</button>
    {/if}
  </div>
{/if}
<section class="generation" aria-label="AI writing">
  <button
    type="button"
    class="generate"
    onclick={() => generating || ongenerate()}
    aria-disabled={generating || undefined}
    disabled={!generating && (!hasSomethingToGoOn || locked || busyElsewhere)}
  >
    {generating ? 'Writing' : advice ? 'Try again' : 'Write the rest with AI'}
  </button>
  <p role="status">
    {#if generating}
      {tokenCount > 0
        ? `${tokenCount} words and marks so far`
        : 'Reading the story, then writing. This can take a while.'}
    {:else}
      {explanation}
    {/if}
  </p>
</section>

<style>
  .generation {
    display: grid;
    gap: 6px;
  }

  .generate {
    padding: 7px 12px;
    border: 1px solid var(--color-ai);
    border-radius: 4px;
    background: none;
    color: var(--color-ai);
    cursor: pointer;
    font: inherit;
    font-weight: 600;
  }

  .generate:hover:not(:disabled, [aria-disabled='true']) {
    background: var(--color-bg-elevated);
  }

  .generate:disabled,
  .generate[aria-disabled='true'] {
    border-color: var(--color-border-default);
    color: var(--color-text-muted);
    cursor: default;
  }

  p {
    margin: 0;
    color: var(--color-text-secondary);
    font-size: 0.8rem;
  }

  .review-error {
    display: grid;
    justify-items: start;
    gap: 6px;
  }

  .review-error p {
    color: var(--color-text-primary);
  }
</style>
