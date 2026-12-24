<script lang="ts">
  import { onMount } from 'svelte';
  import { createProject, importScript, listProjects, loadProject } from '$lib/api.js';
  import { formatProjectModified } from '$lib/projectModified.js';
  import type { Project } from '$lib/projectTypes.js';
  import { notify } from '$lib/stores/notifications.svelte.js';
  import { activateProjectSession } from '$lib/stores/projectSession.js';

  const templates = [
    { id: 'blank', label: 'Blank script', detail: 'One empty scene' },
    { id: 'feature', label: 'Feature film', detail: 'Three acts, 110 pages' },
    { id: 'multi_cam', label: 'Multi-camera sitcom', detail: '22 minutes, quick A and B stories' },
    { id: 'single_cam', label: 'Single-camera comedy', detail: '22 minutes, longer scenes' },
    { id: 'animated', label: 'Animated comedy', detail: '22 minutes, loose structure' },
  ];

  let title = $state('');
  let template = $state('blank');
  let projects: { name: string; path: string; modified: string }[] = $state([]);
  let loading = $state(true);
  let listError: string | null = $state(null);
  let error: string | null = $state(null);
  let busy = $state(false);
  let fileInput: HTMLInputElement | undefined = $state();

  async function readProjects() {
    loading = true;
    listError = null;
    try {
      // Modification times are Unix seconds in text, so numeric order is newest first.
      projects = (await listProjects()).sort((a, b) => Number(b.modified) - Number(a.modified));
    } catch (failure) {
      listError = failure instanceof Error ? failure.message : 'Your projects could not be read.';
    } finally {
      loading = false;
    }
  }

  onMount(() => void readProjects());

  async function open(read: () => Promise<Project>) {
    if (busy) return;
    busy = true;
    error = null;
    try {
      await activateProjectSession(await read());
    } catch (failure) {
      error = failure instanceof Error ? failure.message : 'The project could not be opened.';
    } finally {
      busy = false;
    }
  }

  async function importFile() {
    const file = fileInput?.files?.[0];
    if (!file) return;
    await open(async () => {
      const { project, notices } = await importScript(file.name, await file.text());
      for (const notice of notices) notify('info', notice, 12000);
      return project;
    });
    if (fileInput) fileInput.value = '';
  }
</script>

<main class="start">
  <h1>Eidetic</h1>
  <p class="purpose">Write the scenes you know. The AI drafts the ones you leave open.</p>

  {#if error}<p class="error" role="alert">{error}</p>{/if}

  <div class="columns">
    <form
      onsubmit={(event) => {
        event.preventDefault();
        void open(() => createProject(title.trim(), template));
      }}
    >
      <h2>New script</h2>
      <label for="title">Title</label>
      <!-- svelte-ignore a11y_autofocus -->
      <input id="title" bind:value={title} maxlength="120" required autofocus autocomplete="off" />
      <fieldset>
        <legend>Start from</legend>
        {#each templates as { id, label, detail } (id)}
          <label class="template">
            <input type="radio" name="template" value={id} bind:group={template} />
            <span>{label}</span>
            <span class="detail">{detail}</span>
          </label>
        {/each}
      </fieldset>
      <button type="submit" class="primary" disabled={busy || title.trim() === ''}
        >Create script</button
      >
    </form>

    <section aria-labelledby="open-heading">
      <h2 id="open-heading">Your scripts</h2>
      {#if loading}
        <p class="detail">Reading your scripts</p>
      {:else if listError}
        <p class="error" role="alert">{listError}</p>
        <button type="button" onclick={() => void readProjects()}>Read again</button>
      {:else if projects.length === 0}
        <p class="detail">Scripts you create or import appear here.</p>
      {:else}
        <ul>
          {#each projects as project (project.path)}
            <li>
              <button
                type="button"
                disabled={busy}
                onclick={() => void open(() => loadProject(project.path))}
              >
                <span>{project.name}</span>
                <span class="detail">{formatProjectModified(project.modified)}</span>
              </button>
            </li>
          {/each}
        </ul>
      {/if}
      <h2 class="import">Import a script</h2>
      <p class="detail">Final Draft (.fdx) or Fountain. The file itself is not changed.</p>
      <input
        bind:this={fileInput}
        class="visually-hidden"
        type="file"
        tabindex="-1"
        accept=".fdx,.fountain,.spmd,.txt"
        aria-label="Script file"
        onchange={() => void importFile()}
      />
      <button type="button" disabled={busy} onclick={() => fileInput?.click()}>Choose file</button>
    </section>
  </div>
</main>

<style>
  .start {
    box-sizing: border-box;
    height: 100vh;
    max-width: 880px;
    margin: 0 auto;
    padding: 9vh 32px 32px;
    overflow-y: auto;
  }

  h1 {
    margin: 0;
    font-family: 'Courier Prime', 'Courier New', monospace;
    font-size: 2.4rem;
    font-weight: 700;
    line-height: 1.1;
  }

  .purpose {
    margin: 6px 0 40px;
    color: var(--color-text-secondary);
    font-size: 1.05rem;
  }

  .columns {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(300px, 1fr));
    gap: 48px;
  }

  h2 {
    margin: 0 0 12px;
    font-size: 1rem;
    font-weight: 600;
  }

  .import {
    margin-top: 32px;
  }

  label {
    display: block;
    margin-bottom: 4px;
  }

  #title {
    box-sizing: border-box;
    width: 100%;
    padding: 8px 10px;
    border: 1px solid var(--color-border-default);
    border-radius: 4px;
    background: var(--color-bg-secondary);
    color: var(--color-text-primary);
    font: inherit;
  }

  fieldset {
    margin: 18px 0;
    padding: 0;
    border: 0;
  }

  legend {
    margin-bottom: 4px;
    padding: 0;
  }

  .template {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 0 10px;
    margin: 0;
    padding: 5px 0;
    cursor: pointer;
  }

  .template .detail {
    grid-column: 2;
  }

  .template input {
    align-self: center;
    margin: 0;
    accent-color: var(--color-text-primary);
  }

  .detail {
    margin: 0;
    color: var(--color-text-secondary);
    font-size: 0.85rem;
  }

  ul {
    max-height: 300px;
    margin: 0 -10px;
    padding: 0;
    overflow-y: auto;
    list-style: none;
  }

  button {
    padding: 7px 14px;
    border: 1px solid var(--color-border-default);
    border-radius: 4px;
    background: none;
    color: var(--color-text-primary);
    cursor: pointer;
    font: inherit;
  }

  li button {
    display: flex;
    justify-content: space-between;
    gap: 16px;
    width: 100%;
    padding: 8px 10px;
    border: 0;
    text-align: left;
  }

  button:hover:not(:disabled) {
    background: var(--color-bg-secondary);
  }

  .primary {
    border-color: var(--color-text-primary);
    background: var(--color-text-primary);
    color: var(--color-bg-primary);
    font-weight: 600;
  }

  .primary:hover:not(:disabled) {
    background: var(--color-page);
  }

  button:disabled {
    border-color: var(--color-border-default);
    background: none;
    color: var(--color-text-muted);
    cursor: default;
  }

  .import + .detail {
    margin-bottom: 12px;
  }

  .error {
    margin: 0 0 16px;
    padding: 8px 12px;
    border: 1px solid var(--color-danger-border);
    border-radius: 4px;
    background: var(--color-danger-bg);
  }
</style>
