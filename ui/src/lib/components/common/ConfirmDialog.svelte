<script lang="ts">
  import { answerConfirmation, confirmationState } from '$lib/stores/confirmation.svelte.js';

  let dialog: HTMLDialogElement | undefined = $state();
  let request = $derived(confirmationState.request);

  $effect(() => {
    if (request && dialog && !dialog.open) dialog.showModal();
  });
</script>

{#if request}
  <dialog
    bind:this={dialog}
    aria-labelledby="confirm-title"
    aria-describedby="confirm-message"
    oncancel={(event) => {
      event.preventDefault();
      answerConfirmation(false);
    }}
  >
    <h2 id="confirm-title">{request.title}</h2>
    <p id="confirm-message">{request.message}</p>
    <div class="actions">
      <button type="button" onclick={() => answerConfirmation(false)}>Cancel</button>
      <button type="button" class="danger" onclick={() => answerConfirmation(true)}
        >{request.action}</button
      >
    </div>
  </dialog>
{/if}

<style>
  dialog {
    max-width: 440px;
    margin: auto;
    padding: 20px 24px;
    border: 1px solid var(--color-border-default);
    border-radius: 8px;
    background: var(--color-bg-secondary);
    color: var(--color-text-primary);
  }

  dialog::backdrop {
    background: var(--color-shadow-medium);
  }

  h2 {
    margin: 0 0 8px;
    font-size: 1.05rem;
    font-weight: 600;
  }

  p {
    margin: 0 0 20px;
    color: var(--color-text-secondary);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }

  button {
    padding: 6px 14px;
    border: 1px solid var(--color-border-default);
    border-radius: 4px;
    background: none;
    color: var(--color-text-primary);
    cursor: pointer;
    font: inherit;
  }

  button:hover {
    background: var(--color-bg-elevated);
  }

  .danger {
    border-color: var(--color-danger-light);
    color: var(--color-danger-light);
  }
</style>
