<script lang="ts">
  let { onclose }: { onclose: () => void } = $props();

  let dialog: HTMLDialogElement | undefined = $state();
  $effect(() => dialog?.showModal());

  const groups: { name: string; keys: [string, string][] }[] = [
    {
      name: 'Writing',
      keys: [
        ['Enter', 'Finish this element and start the next'],
        ['Tab', 'Change an empty line, or start the companion element'],
        ['Shift+Enter', 'New line in the same element'],
        [
          'Ctrl+1 to Ctrl+8',
          'Scene heading, action, character, parenthetical, dialogue, transition, shot, note',
        ],
        ['Ctrl+Z, Ctrl+Y', 'Undo, redo'],
        ['Ctrl+F', 'Find and replace'],
      ],
    },
    {
      name: 'Scenes',
      keys: [
        ['Ctrl+Enter', 'New scene after this one'],
        ['Ctrl+J', 'Next unwritten scene'],
        ['Ctrl+Up, Ctrl+Down', 'Previous scene, next scene'],
        ['Ctrl+I', 'Scene details and note'],
        ['F8', 'What needs your decision'],
      ],
    },
    {
      name: 'Workspace',
      keys: [
        ['Ctrl+Shift+F', 'Focus on the page. Escape returns'],
        ['Ctrl+S', 'Save now'],
        ['Ctrl+Shift+E', 'Export PDF'],
        ['F1', 'This list'],
      ],
    },
    {
      name: 'Selected clip on the timeline',
      keys: [
        ['Delete', 'Delete the clip'],
        ['Ctrl+Enter', 'Split the clip at the playhead'],
        ['Alt+Left, Alt+Right', 'Move the clip'],
        ['Alt+Shift+Left, Alt+Shift+Right', 'Resize the clip'],
      ],
    },
  ];
</script>

<dialog bind:this={dialog} aria-labelledby="shortcuts-title" {onclose}>
  <h2 id="shortcuts-title">Keyboard shortcuts</h2>
  <div class="groups">
    {#each groups as group (group.name)}
      <section>
        <h3>{group.name}</h3>
        <dl>
          {#each group.keys as [keys, meaning] (keys)}
            <dt>{keys}</dt>
            <dd>{meaning}</dd>
          {/each}
        </dl>
      </section>
    {/each}
  </div>
  <button type="button" onclick={() => dialog?.close()}>Close</button>
</dialog>

<style>
  dialog {
    max-width: 760px;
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
    margin: 0 0 12px;
    font-size: 1.05rem;
    font-weight: 600;
  }

  h3 {
    margin: 0 0 4px;
    font-size: 0.9rem;
    font-weight: 600;
  }

  .groups {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 16px 32px;
  }

  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 2px 12px;
    margin: 0;
    font-size: 0.85rem;
  }

  dt {
    max-width: 130px;
  }

  dd {
    margin: 0;
    color: var(--color-text-secondary);
  }

  button {
    margin-top: 16px;
    padding: 6px 14px;
    border: 1px solid var(--color-border-default);
    border-radius: 4px;
    background: none;
    color: var(--color-text-primary);
    cursor: pointer;
    font: inherit;
  }
</style>
