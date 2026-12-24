<script lang="ts">
  import { untrack } from 'svelte';
  import 'prosemirror-view/style/prosemirror.css';
  import './pages.css';
  import { editorState } from '$lib/stores/editor.svelte.js';
  import { getScriptDocumentProjectionError } from '$lib/stores/scriptDocumentProjection.svelte.js';
  import { MAIN_SCRIPT_DOCUMENT_ID } from '$lib/stores/scriptDocumentProjection.svelte.js';
  import { mountPages, pageActions, pages } from '$lib/pages/pageSession.svelte.js';
  import FillStatus from './FillStatus.svelte';
  import FindBar from './FindBar.svelte';
  import JustWritten from './JustWritten.svelte';
  import PagesFooter from './PagesFooter.svelte';
  import SceneProblems from './SceneProblems.svelte';

  let desk: HTMLElement | undefined = $state();
  let sheet: HTMLElement | undefined = $state();
  let sample: HTMLElement | undefined = $state();
  let error = $derived(getScriptDocumentProjectionError({ document_id: MAIN_SCRIPT_DOCUMENT_ID }));

  $effect(() => {
    if (!pages.ready || !sheet) return;
    const element = sheet;
    // Mounting reads and writes page state, which must not mount it again.
    return untrack(() => {
      const unmount = mountPages(element);
      pageActions.focus();
      return unmount;
    });
  });

  // Fit the sheet to the panel. The text column always keeps its 60 characters.
  $effect(() => {
    if (!desk || !sheet || !sample) return;
    const parts = { desk, sheet, sample };
    const measure = () => {
      const character = parts.sample.getBoundingClientRect().width / 100;
      if (character === 0) return;
      const spare = Math.max((parts.desk.clientWidth - 48) / character - 60, 6);
      const { style } = parts.sheet;
      style.setProperty('--c', `${character}px`);
      style.setProperty('--left-margin', `${Math.min(15, spare * 0.6) * character}px`);
      style.setProperty('--right-margin', `${Math.min(10, spare * 0.4) * character}px`);
    };
    const observer = new ResizeObserver(measure);
    observer.observe(desk);
    observer.observe(sample);
    return () => observer.disconnect();
  });

  // Choosing a clip on the timeline shows its scene without taking the keyboard.
  $effect(() => {
    const nodeId = editorState.selectedNodeId;
    untrack(() => {
      if (!nodeId || nodeId === pages.sceneId) return;
      if (pages.scenes.some((item) => item.nodeId === nodeId)) pageActions.goTo(nodeId, false);
    });
  });

  let open = $derived(pages.suggestions);
</script>

<div class="script-pages">
  {#if pages.find.open}<FindBar />{/if}
  <SceneProblems />
  <div class="desk" bind:this={desk} onscroll={() => (pages.suggestions = null)}>
    {#if pages.ready}
      <div class="pages" bind:this={sheet}></div>
      <span class="sample" bind:this={sample} aria-hidden="true">{'0'.repeat(100)}</span>
    {:else if error}
      <p class="message" role="alert">{error}</p>
    {:else}
      <p class="message">Opening the script</p>
    {/if}
  </div>
  {#if open}
    <ul
      class="suggestions"
      role="listbox"
      aria-label="Suggestions"
      style="left: {open.left}px; top: {open.top + 4}px"
    >
      {#each open.options as option, index (option)}
        <li
          role="option"
          aria-selected={index === open.selected}
          onpointerdown={(event) => {
            event.preventDefault();
            pageActions.acceptSuggestion(index);
          }}
        >
          {option}
        </li>
      {/each}
    </ul>
    <p class="visually-hidden" aria-live="polite">{open.options[open.selected]}</p>
  {/if}
  <JustWritten />
  <FillStatus />
  <PagesFooter />
</div>

<style>
  .script-pages {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
    background: var(--color-bg-primary);
  }

  .desk {
    flex: 1;
    min-height: 0;
    padding: 24px 24px 0;
    overflow: auto;
  }

  .sample {
    position: fixed;
    top: 0;
    left: 0;
    visibility: hidden;
    font-family: 'Courier Prime', 'Courier New', monospace;
    font-size: 16px;
    pointer-events: none;
  }

  .message {
    margin: 48px auto;
    color: var(--color-text-secondary);
    text-align: center;
  }

  .suggestions {
    position: fixed;
    z-index: 20;
    min-width: 200px;
    margin: 0;
    padding: 4px;
    border: 1px solid var(--color-border-default);
    border-radius: 6px;
    background: var(--color-bg-surface);
    box-shadow: 0 6px 18px var(--color-shadow-medium);
    font-family: 'Courier Prime', 'Courier New', monospace;
    font-size: 15px;
    list-style: none;
  }

  .suggestions li {
    padding: 3px 8px;
    border-radius: 4px;
    cursor: pointer;
  }

  .suggestions li[aria-selected='true'] {
    background: var(--color-bg-hover);
  }
</style>
