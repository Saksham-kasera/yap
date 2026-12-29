<script lang="ts">
  import {
    clearHistory,
    deleteApiKey,
    saveAndTestApiKey,
    setHistoryEnabled,
    testStoredApiKey,
    updateAdvancedSettings,
    updatePowerSettings,
    type AppStateDto,
    type UpdatePowerPayload
  } from '../lib/api';
  import Icons from '../lib/components/Icons.svelte';
  import OriginPopover from '../lib/components/OriginPopover.svelte';
  import ProgressButton, { type ButtonStatus } from '../lib/components/ProgressButton.svelte';
  import SquashToggle from '../lib/components/SquashToggle.svelte';

  interface Props {
    appState: AppStateDto;
    onstate: (next: AppStateDto) => void;
    ontoast: (msg: string) => void;
    oncountchange: () => void;
  }

  let { appState, onstate, ontoast, oncountchange }: Props = $props();

  let keyInput = $state('');
  let keyStatus = $state<ButtonStatus>('idle');
  let keyMessage = $state('');
  let confirmClearOpen = $state(false);
  let advancedOpen = $state(false);

  let sttBaseUrl = $state('');
  let llmBaseUrl = $state('');
  let llmModel = $state('');
  let llmFallback = $state('');
  let customPrompt = $state('');
  let advStatus = $state<ButtonStatus>('idle');

  $effect(() => {
    sttBaseUrl = appState.config.stt_base_url;
    llmBaseUrl = appState.config.llm_base_url;
    llmModel = appState.config.llm_model;
    llmFallback = appState.config.llm_fallback_model ?? '';
    customPrompt = appState.config.custom_cleanup_prompt ?? '';
  });

  function resetKeyStatusLater(): void {
    window.setTimeout(() => {
      if (keyStatus === 'success' || keyStatus === 'error') keyStatus = 'idle';
    }, 2200);
  }

  async function handleSaveAndTest(): Promise<void> {
    if (!keyInput.trim()) return;
    keyStatus = 'loading';
    keyMessage = '';
    try {
      const res = await saveAndTestApiKey(keyInput.trim());
      keyStatus = res.ok ? 'success' : 'error';
      keyMessage = res.message;
      if (res.ok) {
        keyInput = '';
        onstate({ ...appState, has_api_key: true });
      }
    } catch {
      keyStatus = 'error';
      keyMessage = 'Could not save key.';
    }
    resetKeyStatusLater();
  }

  async function handleTestStored(): Promise<void> {
    keyStatus = 'loading';
    keyMessage = '';
    try {
      const res = await testStoredApiKey();
      keyStatus = res.ok ? 'success' : 'error';
      keyMessage = res.message;
    } catch {
      keyStatus = 'error';
      keyMessage = 'Connection check failed.';
    }
    resetKeyStatusLater();
  }

  async function handleDeleteKey(): Promise<void> {
    const next = await deleteApiKey();
    onstate(next);
    keyMessage = '';
    keyStatus = 'idle';
    ontoast('API key removed');
  }

  async function handleHistoryToggle(enabled: boolean): Promise<void> {
    const next = await setHistoryEnabled(enabled);
    onstate(next);
  }

  async function handlePowerToggle(payload: UpdatePowerPayload): Promise<void> {
    try {
      const next = await updatePowerSettings(payload);
      onstate(next);
    } catch {
      ontoast('Could not update setting');
    }
  }

  async function handleClearAll(): Promise<void> {
    confirmClearOpen = false;
    const removed = await clearHistory();
    oncountchange();
    ontoast(removed > 0 ? `Cleared ${removed} entries` : 'History is already empty');
  }

  async function handleSaveAdvanced(evt: SubmitEvent): Promise<void> {
    evt.preventDefault();
    advStatus = 'loading';
    try {
      const next = await updateAdvancedSettings({
        stt_base_url: sttBaseUrl.trim(),
        llm_base_url: llmBaseUrl.trim(),
        llm_model: llmModel.trim(),
        llm_fallback_model: llmFallback.trim() || null,
        custom_cleanup_prompt: customPrompt.trim() || null
      });
      onstate(next);
      advStatus = 'success';
      ontoast('Saved');
    } catch (err) {
      advStatus = 'error';
      ontoast(err instanceof Error ? err.message : 'Invalid setting');
    }
    window.setTimeout(() => {
      if (advStatus !== 'loading') advStatus = 'idle';
    }, 1800);
  }
</script>

<div class="privacy-page">
  <header class="page-head">
    <h1 class="page-heading">Privacy</h1>
  </header>

  <div class="hairline-list">
    <!-- Groq API Key -->
    <div class="hairline-row hairline-row-stack">
      <div class="row-top">
        <div class="row-meta">
          <div class="title-inline">
            <span class="row-title">Groq API key</span>
            {#if appState.has_api_key}
              <span class="yap-badge">
                <Icons name="lock" size={11} />
                <span>{appState.platform === 'macos' ? 'Saved in macOS Keychain' : 'Saved on Windows'}</span>
              </span>
            {/if}
          </div>
          {#if !appState.has_api_key}
            <p class="row-desc">Add your key to start dictating</p>
          {/if}
        </div>

        {#if appState.has_api_key}
          <button type="button" class="yap-btn yap-btn-danger" onclick={handleDeleteKey}>
            Delete Key
          </button>
        {/if}
      </div>

      <div class="key-controls">
        {#if appState.has_api_key && !keyInput}
          <span class="masked-key tabular-nums">gsk_••••••••••••</span>
          <ProgressButton
            status={keyStatus}
            idleLabel="Test Key"
            loadingLabel="Testing…"
            successLabel="Connected"
            errorLabel="Failed"
            variant="secondary"
            onclick={handleTestStored}
          />
          <input
            type="password"
            class="yap-input key-input"
            placeholder="Replace key…"
            aria-label="Replace Groq API key"
            bind:value={keyInput}
          />
        {:else}
          <input
            type="password"
            class="yap-input key-input"
            placeholder="Paste gsk_ key…"
            aria-label="Groq API key"
            bind:value={keyInput}
          />
          <ProgressButton
            status={keyStatus}
            idleLabel="Save & Test"
            loadingLabel="Verifying…"
            successLabel="Connected"
            errorLabel="Failed"
            variant="primary"
            disabled={!keyInput.trim()}
            onclick={handleSaveAndTest}
          />
        {/if}
      </div>

      {#if keyMessage}
        <p class={['key-feedback', keyStatus === 'success' && 'is-ok', keyStatus === 'error' && 'is-err']}>
          {keyMessage}
        </p>
      {/if}
    </div>

    <!-- Save History -->
    <div class="hairline-row">
      <div class="row-meta">
        <span class="row-title">Save history</span>
        <p class="row-desc">Keep past dictations on this PC</p>
      </div>

      <div class="control-inline">
        <OriginPopover
          open={confirmClearOpen}
          onclose={() => (confirmClearOpen = false)}
          align="right"
          width="230px"
        >
          {#snippet trigger()}
            <button
              type="button"
              class="yap-btn yap-btn-danger"
              onclick={() => (confirmClearOpen = !confirmClearOpen)}
              aria-expanded={confirmClearOpen}
            >
              Clear All
            </button>
          {/snippet}
          <div class="confirm-box">
            <p class="confirm-text">Delete all saved dictations permanently?</p>
            <div class="popover-actions">
              <button
                type="button"
                class="yap-btn yap-btn-ghost"
                onclick={() => (confirmClearOpen = false)}
              >
                Cancel
              </button>
              <button type="button" class="yap-btn yap-btn-danger-solid" onclick={handleClearAll}>
                Delete all
              </button>
            </div>
          </div>
        </OriginPopover>

        <SquashToggle
          checked={appState.config.history_enabled}
          onchange={handleHistoryToggle}
          label="Save history"
        />
      </div>
    </div>

    <!-- Edit Mode -->
    <div class="hairline-row">
      <div class="row-meta">
        <span class="row-title">Edit mode</span>
        <p class="row-desc">Rewrite highlighted text with a spoken command</p>
      </div>

      <SquashToggle
        checked={appState.config.edit_mode_enabled ?? true}
        onchange={(enabled) => handlePowerToggle({ edit_mode_enabled: enabled })}
        label="Edit mode"
      />
    </div>

    <!-- Voice Routing -->
    <div class="hairline-row">
      <div class="row-meta">
        <span class="row-title">Voice routing</span>
        <p class="row-desc">Open apps or files, type in another app, or search Google by voice</p>
      </div>

      <SquashToggle
        checked={appState.config.voice_routing_enabled ?? true}
        onchange={(enabled) => handlePowerToggle({ voice_routing_enabled: enabled })}
        label="Voice routing"
      />
    </div>

    <!-- Active Window Context (Opt-in, strictly off by default) -->
    <div class="hairline-row">
      <div class="row-meta">
        <span class="row-title">Active window context</span>
        <p class="row-desc">Share active app and field name — off by default, never screenshots or passwords</p>
      </div>

      <SquashToggle
        checked={appState.config.uia_context_enabled ?? false}
        onchange={(enabled) => handlePowerToggle({ uia_context_enabled: enabled })}
        label="Active window context"
      />
    </div>

    <!-- Collapsed-by-default Advanced disclosure (no subtitle) -->
    <div class="advanced-section">
      <button
        type="button"
        class="advanced-trigger"
        aria-expanded={advancedOpen}
        aria-controls="advanced-fields"
        onclick={() => (advancedOpen = !advancedOpen)}
      >
        <span class="row-title">Advanced</span>
        <span class={['chevron-wrap', advancedOpen && 'is-open']}>
          <Icons name="chevron-down" size={16} />
        </span>
      </button>

      {#if advancedOpen}
        <form id="advanced-fields" class="advanced-body" onsubmit={handleSaveAdvanced}>
          <div class="adv-toggle-row">
            <div class="row-meta">
              <span class="row-title">Original-field insertion</span>
              <p class="row-desc">Return to the starting window if focus changed — off by default</p>
            </div>

            <SquashToggle
              checked={appState.config.original_field_insertion_enabled ?? false}
              onchange={(enabled) =>
                handlePowerToggle({ original_field_insertion_enabled: enabled })}
              label="Original-field insertion"
            />
          </div>

          <div class="adv-grid">
            <div class="adv-field">
              <label class="field-label" for="adv-stt-url">STT Base URL</label>
              <input id="adv-stt-url" type="text" class="yap-input" bind:value={sttBaseUrl} spellcheck="false" />
            </div>
            <div class="adv-field">
              <label class="field-label" for="adv-llm-url">LLM Base URL</label>
              <input id="adv-llm-url" type="text" class="yap-input" bind:value={llmBaseUrl} spellcheck="false" />
            </div>
            <div class="adv-field">
              <label class="field-label" for="adv-llm-model">Cleanup model</label>
              <input id="adv-llm-model" type="text" class="yap-input" bind:value={llmModel} spellcheck="false" />
            </div>
            <div class="adv-field">
              <label class="field-label" for="adv-llm-fallback">Fallback model</label>
              <input
                id="adv-llm-fallback"
                type="text"
                class="yap-input"
                placeholder="Optional"
                bind:value={llmFallback}
                spellcheck="false"
              />
            </div>
          </div>

          <div class="adv-field">
            <label class="field-label" for="adv-custom-prompt">Custom instructions</label>
            <textarea
              id="adv-custom-prompt"
              class="yap-textarea"
              rows="3"
              placeholder="Optional extra formatting rules."
              bind:value={customPrompt}
            ></textarea>
          </div>

          <div class="adv-footer">
            <ProgressButton
              type="submit"
              status={advStatus}
              idleLabel="Save"
              loadingLabel="Saving…"
              successLabel="Saved"
              errorLabel="Invalid"
              variant="primary"
            />
          </div>
        </form>
      {/if}
    </div>
  </div>
</div>

<style>
  .privacy-page {
    display: flex;
    flex-direction: column;
    gap: 20px;
  }

  .row-top {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 16px;
  }

  .title-inline {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
  }

  .control-inline {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-shrink: 0;
  }

  .key-controls {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
  }

  .masked-key {
    display: inline-flex;
    align-items: center;
    height: 34px;
    padding: 0 11px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border);
    background: var(--bg-subtle);
    font-family: var(--font-mono);
    font-size: 12.5px;
    color: var(--ink);
  }

  .key-input {
    flex: 1;
    min-width: 170px;
  }

  .key-feedback {
    margin: 0;
    font-size: 12px;
    color: var(--ink-muted);
  }
  .key-feedback.is-ok {
    color: var(--success);
  }
  .key-feedback.is-err {
    color: var(--error);
  }

  .confirm-box {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .confirm-text {
    margin: 0;
    font-size: 12.5px;
    color: var(--ink);
    line-height: 1.4;
  }

  .popover-actions {
    display: flex;
    justify-content: flex-end;
    gap: 6px;
  }

  .yap-btn-danger-solid {
    background: var(--error);
    color: #FFFFFF;
  }

  .advanced-section {
    border-bottom: 0;
  }

  .advanced-trigger {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    width: 100%;
    padding: 15px 0;
    border: 0;
    background: transparent;
    text-align: left;
    cursor: pointer;
  }

  .chevron-wrap {
    display: inline-flex;
    color: var(--ink-muted);
    transition: transform 200ms var(--ease-spring);
  }

  .chevron-wrap.is-open {
    transform: rotate(180deg);
  }

  .advanced-body {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 2px 0 18px;
    animation: reveal-down 180ms var(--ease-spring);
  }

  .adv-toggle-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 20px;
    padding: 6px 0 14px;
    border-bottom: 1px solid var(--row-divider);
  }

  .adv-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 10px;
  }

  .adv-field {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .field-label {
    font-size: 11.5px;
    font-weight: 500;
    color: var(--ink-muted);
  }

  .adv-footer {
    display: flex;
    justify-content: flex-end;
  }

  @keyframes reveal-down {
    from {
      opacity: 0;
      transform: translateY(-4px);
    }
    to {
      opacity: 1;
      transform: translateY(0);
    }
  }
</style>
