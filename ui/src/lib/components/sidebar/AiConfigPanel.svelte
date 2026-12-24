<script lang="ts">
  import type { AiConfig, BackendType } from '$lib/aiTypes.js';
  import { getAiConfig, updateAiConfig } from '$lib/api.js';
  import { aiStatusState, refreshAiStatus } from '$lib/stores/aiStatus.svelte.js';

  const BACKEND_BASE_URLS: Record<BackendType, string> = {
    llama_cpp: 'http://127.0.0.1:18080/v1',
    open_router: 'https://openrouter.ai/api/v1',
  };

  let config = $state<AiConfig>({
    backend_type: 'llama_cpp',
    model: 'auto',
    temperature: 0.7,
    max_tokens: 4096,
    base_url: BACKEND_BASE_URLS.llama_cpp,
    api_key: null,
    context_tokens: 32768,
    context_from_model: true,
    plan_scenes: true,
  });

  /** The settings in use are on screen. Saving before that would replace them. */
  let loaded = $state(false);
  let loadError = $state(false);
  let saving = $state(false);
  let statusMessage = $state('');
  let reported = $derived(
    aiStatusState.status?.connected ? (aiStatusState.status.context_tokens ?? null) : null,
  );
  let isLocalBackend = $derived(config.backend_type === 'llama_cpp');

  const words = (tokens: number) => (Math.round((tokens * 0.75) / 100) * 100).toLocaleString('en');

  async function load() {
    loadError = false;
    try {
      config = await getAiConfig();
      loaded = true;
    } catch {
      loadError = true;
    }
  }

  async function checkStatus() {
    await refreshAiStatus();
  }

  async function handleSave() {
    saving = true;
    statusMessage = '';

    try {
      await updateAiConfig(config);
      await checkStatus();
      statusMessage = aiStatusState.status?.connected
        ? 'Saved. The AI is ready.'
        : 'Saved, but the model did not answer.';
    } catch {
      statusMessage = 'The settings were not saved. Try again.';
    }

    saving = false;
  }

  function handleBackendChange(e: Event) {
    const value = (e.target as HTMLSelectElement).value as BackendType;
    config.backend_type = value;
    config.base_url = BACKEND_BASE_URLS[value];
    if (value !== 'open_router') {
      config.api_key = null;
    }
  }

  function modelPlaceholder(backendType: BackendType): string {
    if (backendType === 'open_router') {
      return 'openai/gpt-4.1-mini';
    }
    return 'auto (detect available model)';
  }

  // Check status on mount.
  $effect(() => {
    void load();
    void checkStatus();
  });
</script>

<div class="ai-config">
  <div class="status-row">
    <span
      class="status-dot"
      class:connected={aiStatusState.status?.connected}
      class:disconnected={aiStatusState.status && !aiStatusState.status.connected}
    ></span>
    <span class="status-text">
      {#if aiStatusState.status?.connected}
        Connected to {aiStatusState.status.model || config.model}
      {:else if aiStatusState.status?.error}
        {aiStatusState.status.error}
      {:else}
        Checking
      {/if}
    </span>
  </div>

  <label class="field">
    <span class="field-label">Where the AI runs</span>
    <select value={config.backend_type} onchange={handleBackendChange}>
      <option value="llama_cpp">On this computer (llama.cpp)</option>
      <option value="open_router">OpenRouter (cloud)</option>
    </select>
  </label>

  <label class="field">
    <span class="field-label">Model</span>
    <input
      type="text"
      bind:value={config.model}
      placeholder={modelPlaceholder(config.backend_type)}
    />
  </label>

  {#if isLocalBackend}
    <label class="field">
      <span class="field-label">Address</span>
      <input
        type="text"
        bind:value={config.base_url}
        placeholder={BACKEND_BASE_URLS[config.backend_type]}
      />
    </label>
  {:else}
    <label class="field">
      <span class="field-label">API key</span>
      <input type="password" bind:value={config.api_key} placeholder="sk-or-..." />
    </label>
  {/if}

  <label class="field">
    <span class="field-label"
      >Variety <span class="field-value">{config.temperature.toFixed(1)}</span></span
    >
    <input type="range" min="0" max="2" step="0.1" bind:value={config.temperature} />
  </label>

  <label class="field">
    <span class="field-label">Longest answer, in tokens</span>
    <input type="number" bind:value={config.max_tokens} min="256" max="32768" step="256" />
  </label>

  <fieldset>
    <legend>How much of your story the model reads at once</legend>
    <label class="check">
      <input type="checkbox" bind:checked={config.context_from_model} />
      <span>Use the size the model reports</span>
    </label>
    <p>
      {#if reported !== null && config.context_from_model}
        This model holds {reported.toLocaleString('en')} tokens, about {words(reported)} words, for the
        story it reads and the scene it writes together.
      {:else if config.context_from_model}
        {aiStatusState.status?.connected
          ? 'This model does not report its size, so the number below is used. Enter the context size it was started with.'
          : 'The size is read when the model answers. Until then the number below is used.'}
      {:else}
        Enter the context size the model was started with. A number that is too high makes long
        scenes fail.
      {/if}
    </p>
    {#if reported === null || !config.context_from_model}
      <label class="field">
        <span class="field-label">Context size, in tokens</span>
        <input type="number" bind:value={config.context_tokens} min="2048" step="1024" />
      </label>
    {/if}
  </fieldset>

  <fieldset>
    <legend>Keeping the story straight</legend>
    <label class="check">
      <input type="checkbox" bind:checked={config.plan_scenes} />
      <span>Work out what each scene decides before writing it</span>
    </label>
    <p>
      Later scenes then follow it, and anything that disagrees with your story becomes a question
      for you. Scenes are written faster without it, but later ones may forget what happened.
    </p>
  </fieldset>

  <div class="save">
    {#if statusMessage}
      <p class="save-message" role="status" class:success={aiStatusState.status?.connected}>
        {statusMessage}
      </p>
    {/if}
    {#if loadError}
      <p role="alert">The settings in use could not be read, so they cannot be changed yet.</p>
      <button class="save-btn" type="button" onclick={() => void load()}>Read them again</button>
    {:else}
      <button class="save-btn" type="button" onclick={handleSave} disabled={saving || !loaded}>
        {saving ? 'Saving' : 'Save & Connect'}
      </button>
    {/if}
  </div>
</div>

<style>
  .ai-config {
    overflow-y: auto;
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .status-row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 12px;
    background: var(--color-bg-surface);
    border-radius: 6px;
    border: 1px solid var(--color-border-subtle);
  }

  .status-dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--color-text-muted);
    flex-shrink: 0;
  }

  .status-dot.connected {
    background: var(--color-success);
  }

  .status-dot.disconnected {
    background: var(--color-danger);
  }

  .status-text {
    font-size: 0.75rem;
    color: var(--color-text-secondary);
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .field-label {
    font-size: 0.8rem;
    color: var(--color-text-secondary);
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .field-value {
    color: var(--color-text-primary);
  }

  fieldset {
    display: grid;
    gap: 6px;
    margin: 0;
    padding: 0;
    border: 0;
  }

  legend {
    margin-bottom: 6px;
    padding: 0;
    font-size: 0.85rem;
    font-weight: 600;
  }

  .check {
    display: flex;
    gap: 8px;
    align-items: baseline;
    font-size: 0.85rem;
  }

  p {
    margin: 0;
    color: var(--color-text-secondary);
    font-size: 0.8rem;
  }

  .field select,
  .field input[type='text'],
  .field input[type='password'],
  .field input[type='number'] {
    padding: 6px 8px;
    background: var(--color-bg-surface);
    color: var(--color-text-primary);
    border: 1px solid var(--color-border-default);
    border-radius: 4px;
    font-size: 0.8rem;
    font-family: inherit;
  }

  .field input[type='range'] {
    width: 100%;
    accent-color: var(--color-accent);
  }

  /* Always in view, so that pressing the button is seen to have worked. */
  .save {
    position: sticky;
    bottom: -12px;
    display: grid;
    gap: 6px;
    margin: 0 -12px -12px;
    padding: 10px 12px 12px;
    border-top: 1px solid var(--color-border-subtle);
    background: var(--color-bg-secondary);
  }

  .save-btn {
    padding: 8px 16px;
    background: none;
    color: var(--color-text-primary);
    border: 1px solid var(--color-border-default);
    border-radius: 4px;
    cursor: pointer;
    font-size: 0.8rem;
    font-family: inherit;
  }

  .save-btn:hover:not(:disabled) {
    background: var(--color-bg-elevated);
  }

  .save-btn:disabled {
    color: var(--color-text-muted);
    cursor: default;
  }

  .save-message {
    font-size: 0.75rem;
    color: var(--color-danger-light);
  }

  .save-message.success {
    color: var(--color-success);
  }
</style>
