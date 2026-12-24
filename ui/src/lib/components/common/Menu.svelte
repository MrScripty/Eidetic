<script lang="ts">
  export interface MenuItem {
    label: string;
    shortcut?: string;
    action: () => void;
  }

  let { label, items }: { label: string; items: MenuItem[] } = $props();

  let open = $state(false);
  let root: HTMLElement | undefined = $state();
  let button: HTMLButtonElement | undefined = $state();

  $effect(() => {
    if (open) root?.querySelector<HTMLElement>('[role="menuitem"]')?.focus();
  });

  function close(refocus: boolean) {
    open = false;
    if (refocus) button?.focus();
  }

  function onkeydown(event: KeyboardEvent) {
    if (!open) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      close(true);
      return;
    }
    const step = event.key === 'ArrowDown' ? 1 : event.key === 'ArrowUp' ? -1 : 0;
    if (step === 0) return;
    event.preventDefault();
    const options = [...(root?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? [])];
    const at = options.indexOf(document.activeElement as HTMLElement);
    options[(at + step + options.length) % options.length]?.focus();
  }
</script>

<div
  class="menu"
  bind:this={root}
  role="presentation"
  {onkeydown}
  onfocusout={(event) => {
    if (!root?.contains(event.relatedTarget as Node | null)) open = false;
  }}
>
  <button
    type="button"
    class="toolbar-button"
    bind:this={button}
    aria-haspopup="menu"
    aria-expanded={open}
    onclick={() => (open = !open)}>{label}</button
  >
  {#if open}
    <div class="items" role="menu" aria-label={label}>
      {#each items as item (item.label)}
        <button
          type="button"
          role="menuitem"
          tabindex="-1"
          onclick={() => {
            close(true);
            item.action();
          }}
        >
          <span>{item.label}</span>
          {#if item.shortcut}<kbd>{item.shortcut}</kbd>{/if}
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .menu {
    position: relative;
  }

  .items {
    position: absolute;
    z-index: 30;
    top: calc(100% + 4px);
    right: 0;
    min-width: 220px;
    padding: 4px;
    border: 1px solid var(--color-border-default);
    border-radius: 6px;
    background: var(--color-bg-secondary);
    box-shadow: 0 6px 18px var(--color-shadow-medium);
  }

  .items button {
    display: flex;
    justify-content: space-between;
    gap: 24px;
    width: 100%;
    padding: 6px 10px;
    border: 0;
    border-radius: 4px;
    background: none;
    color: var(--color-text-primary);
    cursor: pointer;
    font: inherit;
    text-align: left;
    white-space: nowrap;
  }

  .items button:hover,
  .items button:focus-visible {
    --color-text-muted: var(--color-text-secondary);
    background: var(--color-bg-elevated);
  }

  kbd {
    color: var(--color-text-muted);
    font: inherit;
  }
</style>
