<script lang="ts">
  import './review.css';
  import type { StoryStatement } from '$lib/storyReviewTypes.js';

  let {
    statement,
    busy,
    onsave,
    oncancel,
  }: {
    statement: StoryStatement;
    busy: boolean;
    /** Resolves to what is wrong with the value, or null when it was taken. */
    onsave: (value: string) => Promise<string | null>;
    oncancel: () => void;
  } = $props();

  const id = $props.id();
  const edit = $derived(statement.edit);
  const choices = $derived(edit.choices ?? []);
  // The editor opens on one value and keeps what is typed from then on.
  // svelte-ignore state_referenced_locally
  let value = $state(statement.edit.value);
  let error = $state<string | null>(null);
  let field: HTMLElement | undefined = $state();

  $effect(() => {
    field?.focus();
    if (field instanceof HTMLInputElement) field.select();
  });

  function leave(event: KeyboardEvent) {
    if (event.key !== 'Escape') return;
    event.preventDefault();
    oncancel();
  }

  async function save(event: SubmitEvent) {
    event.preventDefault();
    error = await onsave(value);
    if (error) field?.focus();
  }
</script>

<form onsubmit={(event) => void save(event)}>
  <label for="{id}-value"
    >{edit.kind === 'holds' && edit.only_choices ? `Who has ${edit.about}` : edit.about}</label
  >
  {#if edit.only_choices}
    <select id="{id}-value" bind:this={field} bind:value disabled={busy} onkeydown={leave}>
      {#each choices as choice (choice)}<option value={choice}>{choice}</option>{/each}
    </select>
  {:else}
    <input
      id="{id}-value"
      type="text"
      autocomplete="off"
      list={choices.length > 0 ? `${id}-choices` : undefined}
      bind:this={field}
      bind:value
      disabled={busy}
      onkeydown={leave}
      aria-invalid={error !== null}
      aria-describedby={error ? `${id}-error` : undefined}
    />
    {#if choices.length > 0}
      <datalist id="{id}-choices">
        {#each choices as choice (choice)}<option value={choice}></option>{/each}
      </datalist>
    {/if}
  {/if}
  {#if error}<p class="review-error" id="{id}-error" role="alert">{error}</p>{/if}
  <div>
    <button
      type="submit"
      class="review-action"
      disabled={busy || value.trim() === '' || value.trim() === edit.value}
      >Save this instead</button
    >
    <button type="button" class="review-action" disabled={busy} onclick={oncancel}>Cancel</button>
  </div>
</form>

<style>
  form {
    display: grid;
    gap: 6px;
  }

  label {
    color: var(--color-text-secondary);
    font-size: 0.8rem;
  }

  input,
  select {
    width: 100%;
    padding: 5px 8px;
    border: 1px solid var(--color-border-default);
    border-radius: 4px;
    background: var(--color-bg-primary);
    color: var(--color-text-primary);
    font: inherit;
    font-size: 0.9rem;
  }

  div {
    display: flex;
    gap: 6px;
  }
</style>
