<script lang="ts">
  import {
    beginHotkeyCapture,
    cancelHotkeyCapture,
    completeOnboarding,
    downloadLocalModel,
    getMacPermissions,
    listLocalModels,
    listMicrophones,
    onYapEvent,
    openMacPermissionSettings,
    saveAndTestApiKey,
    setEngineMode,
    startMicTest,
    stopMicTest,
    updateTalkSettings,
    type AppStateDto,
    type HotkeyCapturedEvent,
    type LocalModelStatusDto,
    type MacPermissionsDto,
    type MicLevelEvent,
    type MicrophoneDto,
    type ModelDownloadProgressEvent
  } from '../lib/api';
  import GlideTabs, { type GlideTabItem } from '../lib/components/GlideTabs.svelte';
  import Icons from '../lib/components/Icons.svelte';
  import ProgressButton, { type ButtonStatus } from '../lib/components/ProgressButton.svelte';

  interface Props {
    appState: AppStateDto;
    onstate: (next: AppStateDto) => void;
  }

  let { appState, onstate }: Props = $props();

  let step = $state<1 | 2 | 3>(1);
  let slideDir = $state<1 | -1>(1);

  let mics = $state<MicrophoneDto[]>([]);
  let micLevel = $state(0);
  let micActive = $state(false);

  let capturingKey = $state(false);

  let engineTab = $state<'cloud' | 'offline'>('cloud');
  let apiKeyInput = $state('');
  let keyStatus = $state<ButtonStatus>('idle');
  let keyMessage = $state('');
  let finishing = $state(false);
  let practiceText = $state('');
  let practiceEl: HTMLTextAreaElement | undefined = $state();

  const ENGINE_ITEMS: GlideTabItem[] = [
    { id: 'cloud', label: 'Cloud · Groq' },
    { id: 'offline', label: 'Offline' }
  ];

  let isMac = $derived(appState.platform === 'macos');
  let vaultLabel = $derived(isMac ? 'macOS Keychain' : 'Windows');
  let macPerms = $state<MacPermissionsDto | null>(null);

  $effect(() => {
    macPerms = appState.mac_permissions ?? null;
  });

  async function refreshMacPerms(): Promise<void> {
    try {
      macPerms = await getMacPermissions();
    } catch {
      // ignore outside macOS
    }
  }

  let localModels = $state<LocalModelStatusDto[]>([]);
  let dlProgress = $state<Record<string, ModelDownloadProgressEvent>>({});

  async function refreshModels(): Promise<void> {
    try {
      localModels = await listLocalModels();
    } catch {
      localModels = [];
    }
  }

  $effect(() => {
    void listMicrophones().then((list) => {
      mics = list;
    });
    void refreshModels();
  });

  $effect(() => {
    let unlistenDl: (() => void) | undefined;
    void onYapEvent<ModelDownloadProgressEvent>('yap://model-download-progress', (evt) => {
      dlProgress = { ...dlProgress, [evt.model_id]: evt };
      if (evt.phase === 'ready' || evt.phase === 'cancelled' || evt.phase === 'error') {
        void refreshModels();
      }
    }).then((fn) => {
      unlistenDl = fn;
    });
    return () => {
      unlistenDl?.();
    };
  });

  function formatModelPct(id: string): string {
    const p = dlProgress[id];
    if (!p) return '';
    if (p.phase === 'verifying') return 'Verifying…';
    if (p.phase === 'extracting') return 'Installing…';
    if (p.total_bytes && p.total_bytes > 0) {
      return `${Math.min(100, Math.round((p.downloaded_bytes / p.total_bytes) * 100))}%`;
    }
    return 'Downloading…';
  }

  async function handleSelectLocalModel(modelId: string): Promise<void> {
    try {
      const next = await setEngineMode('local', modelId);
      onstate(next);
      await refreshModels();
    } catch {
      // ignore in onboarding preview
    }
  }

  async function handleDownloadLocalModel(modelId: string): Promise<void> {
    try {
      await downloadLocalModel(modelId);
    } catch {
      // progress event reports errors
    }
  }

  $effect(() => {
    let unlistenMic: (() => void) | undefined;
    let unlistenKey: (() => void) | undefined;
    void onYapEvent<MicLevelEvent>('yap://mic-level', (evt) => {
      micLevel = Math.max(0, Math.min(1, evt.rms * 2.15));
    }).then((fn) => {
      unlistenMic = fn;
    });
    void onYapEvent<HotkeyCapturedEvent>('yap://hotkey-captured', (evt) => {
      capturingKey = false;
      if (!evt.cancelled && evt.display) {
        onstate({
          ...appState,
          config: { ...appState.config, hold_shortcut_display: evt.display }
        });
      }
    }).then((fn) => {
      unlistenKey = fn;
    });
    return () => {
      unlistenMic?.();
      unlistenKey?.();
      if (micActive) void stopMicTest();
      if (capturingKey) void cancelHotkeyCapture();
    };
  });

  $effect(() => {
    if (step === 1) {
      if (!micActive) {
        micActive = true;
        void startMicTest(appState.config.selected_microphone).catch(() => {
          micActive = false;
        });
      }
    } else if (micActive) {
      micActive = false;
      micLevel = 0;
      void stopMicTest();
    }
    if (step !== 2 && capturingKey) {
      capturingKey = false;
      void cancelHotkeyCapture();
    }
    if (step === 3) {
      window.setTimeout(() => practiceEl?.focus(), 200);
    }
  });

  function goToStep(next: 1 | 2 | 3): void {
    if (next === step) return;
    slideDir = next > step ? 1 : -1;
    step = next;
  }

  async function handleMicChange(evt: Event): Promise<void> {
    const val = (evt.currentTarget as HTMLSelectElement).value;
    const selected_microphone = val === '__default__' ? null : val;
    const next = await updateTalkSettings({ selected_microphone });
    onstate(next);
    if (micActive) {
      await stopMicTest();
      await startMicTest(selected_microphone);
    }
  }

  async function toggleKeyCapture(): Promise<void> {
    if (capturingKey) {
      capturingKey = false;
      await cancelHotkeyCapture();
      return;
    }
    capturingKey = true;
    await beginHotkeyCapture();
  }

  async function handleSaveKey(): Promise<void> {
    if (!apiKeyInput.trim()) return;
    keyStatus = 'loading';
    keyMessage = '';
    try {
      const res = await saveAndTestApiKey(apiKeyInput.trim());
      keyStatus = res.ok ? 'success' : 'error';
      keyMessage = res.message;
      if (res.ok) {
        apiKeyInput = '';
        onstate({ ...appState, has_api_key: true });
      }
    } catch {
      keyStatus = 'error';
      keyMessage = 'Could not verify key.';
    }
    window.setTimeout(() => {
      if (keyStatus === 'success' || keyStatus === 'error') keyStatus = 'idle';
    }, 2400);
  }

  async function handleFinish(): Promise<void> {
    finishing = true;
    if (micActive) {
      micActive = false;
      await stopMicTest();
    }
    await completeOnboarding();
    finishing = false;
  }
</script>

<div class="onboard-shell">
  <header class="onboard-top">
    <div class="brand-inline">
      <Icons name="yap" size={24} />
      <span class="brand-name font-editorial">{appState.app_name}</span>
    </div>

    <ol class="step-indicators" aria-label="Setup progress">
      {#each [1, 2, 3] as s (s)}
        <li
          class={['step-item tabular-nums', step === s && 'is-current', step > s && 'is-done']}
        >
          <span class="step-num">{s}</span>
        </li>
        {#if s < 3}
          <li class="step-sep" aria-hidden="true"></li>
        {/if}
      {/each}
    </ol>

    <span class="step-count tabular-nums">{step} / 3</span>
  </header>

  <main class="onboard-body yap-scroll">
    {#key step}
      <div class="step-panel" style="--slide-from: {slideDir * 16}px;">
        {#if step === 1}
          <h1 class="page-heading">Test your mic</h1>
          <p class="page-lead">Say a quick hello to make sure Yap hears you clearly.</p>

          <div class="hairline-list step-list">
            <div class="hairline-row hairline-row-stack">
              <label class="row-title" for="onboard-mic-select">Microphone</label>
              <select
                id="onboard-mic-select"
                class="yap-select"
                value={appState.config.selected_microphone ?? '__default__'}
                onchange={handleMicChange}
              >
                <option value="__default__">System Default</option>
                {#each mics as mic (mic.name)}
                  <option value={mic.name}>{mic.name}{mic.is_default ? ' (Default)' : ''}</option>
                {/each}
              </select>
            </div>

            <div class="hairline-row hairline-row-stack">
              <span class="row-title">Voice level</span>
              <div class="rms-track" aria-label="Microphone level meter">
                {#each Array.from({ length: 32 }) as _, i (i)}
                  <span
                    class={['rms-bar', micLevel >= ((i + 1) / 32) * 0.85 && 'is-lit']}
                    style="height: {Math.round(24 + (i % 4) * 10 + (micLevel >= ((i + 1) / 32) * 0.85 ? micLevel * 48 : 0))}%;"
                  ></span>
                {/each}
              </div>
              <p class="row-desc">
                {micLevel > 0.14 ? 'Sounds clear.' : 'Say “Hello Yap” to watch the bars move.'}
              </p>
            </div>
          </div>
        {:else if step === 2}
          <h1 class="page-heading">Press your talk key</h1>
          <p class="page-lead">Hold to speak and release to paste right where you are typing.</p>

          <div class="key-stage">
            <button
              type="button"
              class={['key-pad', capturingKey && 'is-capturing']}
              onclick={toggleKeyCapture}
            >
              <span class="key-display">
                {capturingKey ? 'Press any key…' : appState.config.hold_shortcut_display}
              </span>
              <span class="key-hint">
                {capturingKey
                  ? 'Press Esc to keep your current key'
                  : 'Click to record a different key'}
              </span>
            </button>

            <p class="hotkey-guide">
              <span><kbd class="yap-kbd">Hold</kbd> dictate</span>
              <span class="guide-sep" aria-hidden="true">·</span>
              <span><kbd class="yap-kbd">Double-tap</kbd> lock hands-free</span>
              <span class="guide-sep" aria-hidden="true">·</span>
              <span><kbd class="yap-kbd">Esc</kbd> cancel</span>
            </p>

            {#if isMac}
              <div class="mac-perms-box">
                <div class="mac-perm-row">
                  <span class="mac-perm-label">
                    Accessibility
                    <span class={['yap-badge', macPerms?.accessibility && 'is-ok']}>
                      {macPerms?.accessibility ? 'Allowed' : 'Needed to paste'}
                    </span>
                  </span>
                  <button
                    type="button"
                    class="yap-btn-soft"
                    onclick={() => void openMacPermissionSettings('accessibility')}
                  >
                    Open Settings
                  </button>
                </div>
                <div class="mac-perm-row">
                  <span class="mac-perm-label">
                    Input Monitoring
                    <span class={['yap-badge', macPerms?.input_monitoring && 'is-ok']}>
                      {macPerms?.input_monitoring ? 'Allowed' : 'Needed for hotkey'}
                    </span>
                  </span>
                  <button
                    type="button"
                    class="yap-btn-soft"
                    onclick={() => void openMacPermissionSettings('input_monitoring')}
                  >
                    Open Settings
                  </button>
                </div>
                <button type="button" class="yap-btn-ghost mac-refresh-btn" onclick={refreshMacPerms}>
                  Refresh permission status
                </button>
              </div>
            {/if}
          </div>
        {:else}
          <h1 class="page-heading">Connect &amp; speak your first sentence</h1>
          <p class="page-lead">Add your Groq key for fast cloud dictation, then try it below.</p>

          <div class="engine-wrap">
            <GlideTabs
              items={ENGINE_ITEMS}
              value={engineTab}
              onchange={(id) => (engineTab = id as 'cloud' | 'offline')}
              ariaLabel="Speech engine mode"
              roleMode="tablist"
            />
          </div>

          {#if engineTab === 'cloud'}
            <div class="connect-block">
              <div class="key-row">
                <input
                  type="password"
                  class="yap-input key-input"
                  placeholder={appState.has_api_key ? 'Key saved — paste to replace…' : 'Paste Groq API key (gsk_…)'}
                  aria-label="Groq API key"
                  bind:value={apiKeyInput}
                />
                <ProgressButton
                  status={keyStatus}
                  idleLabel="Save & Verify"
                  loadingLabel="Checking…"
                  successLabel="Verified"
                  errorLabel="Failed"
                  variant="primary"
                  disabled={!apiKeyInput.trim()}
                  onclick={handleSaveKey}
                />
              </div>
              <p class={['row-desc', (keyStatus === 'success' || (appState.has_api_key && !keyMessage)) && 'is-ok']}>
                {#if keyMessage}
                  {keyMessage}
                {:else if appState.has_api_key}
                  Key saved securely in {vaultLabel}.
                {:else}
                  Saved securely in {vaultLabel} — nothing else gets sent.
                {/if}
              </p>
            </div>
          {:else}
            <div class="offline-note">
              <p class="row-desc">
                Download a local speech model to dictate with zero internet. It unloads after 5 idle minutes.
              </p>
              {#each localModels.slice(0, 2) as model (model.id)}
                {@const p = dlProgress[model.id]}
                {@const busy = p && (p.phase === 'downloading' || p.phase === 'verifying' || p.phase === 'extracting')}
                <div class="onboard-model-row">
                  <div class="onboard-model-meta">
                    <span class="onboard-model-name">
                      {model.name}
                      {#if model.recommended}
                        <span class="yap-badge">Recommended</span>
                      {/if}
                    </span>
                    <span class="row-desc">{model.languages_label} · ~{model.approx_size_mb} MB</span>
                  </div>
                  {#if model.installed}
                    <button
                      type="button"
                      class="yap-btn yap-btn-ghost"
                      disabled={model.active && appState.config.engine === 'local'}
                      onclick={() => handleSelectLocalModel(model.id)}
                    >
                      {model.active && appState.config.engine === 'local' ? 'Active' : 'Use'}
                    </button>
                  {:else if busy}
                    <span class="row-desc tabular-nums">{formatModelPct(model.id)}</span>
                  {:else}
                    <button
                      type="button"
                      class="yap-btn yap-btn-primary"
                      onclick={() => handleDownloadLocalModel(model.id)}
                    >
                      Download
                    </button>
                  {/if}
                </div>
              {/each}
            </div>
          {/if}

          <div class="practice-block">
            <label class="field-label" for="practice-box">
              Dictate your first sentence here ({appState.config.hold_shortcut_display})
            </label>
            <textarea
              bind:this={practiceEl}
              id="practice-box"
              class="yap-textarea practice-area"
              rows="3"
              placeholder="Click here, hold {appState.config.hold_shortcut_display}, and speak naturally…"
              bind:value={practiceText}
            ></textarea>
          </div>
        {/if}
      </div>
    {/key}
  </main>

  <footer class="onboard-foot">
    <button
      type="button"
      class="yap-btn yap-btn-ghost"
      disabled={step === 1}
      onclick={() => goToStep((step - 1) as 1 | 2 | 3)}
    >
      Back
    </button>

    {#if step < 3}
      <button
        type="button"
        class="yap-btn yap-btn-primary"
        onclick={() => goToStep((step + 1) as 1 | 2 | 3)}
      >
        Next
      </button>
    {:else}
      <button
        type="button"
        class="yap-btn yap-btn-primary"
        disabled={finishing}
        onclick={handleFinish}
      >
        {finishing ? 'Closing…' : 'Done — Run in Tray'}
      </button>
    {/if}
  </footer>
</div>

<style>
  .onboard-shell {
    display: flex;
    flex-direction: column;
    width: 100%;
    height: 100%;
    background: var(--bg-canvas);
  }

  .onboard-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 16px 26px;
    border-bottom: 1px solid var(--border);
    background: var(--bg-sidebar);
  }

  .brand-inline {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }

  .brand-name {
    font-size: 19px;
    line-height: 1;
  }

  .step-indicators {
    display: flex;
    align-items: center;
    gap: 8px;
    list-style: none;
    margin: 0;
    padding: 0;
  }

  .step-num {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 22px;
    height: 22px;
    border-radius: 50%;
    border: 1px solid var(--border-hover);
    font-size: 11px;
    font-weight: 500;
    color: var(--ink-muted);
    transition: background-color 180ms ease, color 180ms ease, border-color 180ms ease;
  }

  .step-item.is-current .step-num {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--accent-ink);
  }

  .step-item.is-done .step-num {
    background: var(--accent-soft);
    border-color: var(--accent);
    color: var(--accent-soft-ink);
  }

  .step-sep {
    width: 22px;
    height: 1px;
    background: var(--border-hover);
  }

  .step-count {
    font-size: 12px;
    color: var(--ink-muted);
  }

  .onboard-body {
    flex: 1;
    overflow-y: auto;
    overflow-x: hidden;
    padding: 36px 40px 24px;
  }

  .step-panel {
    display: flex;
    flex-direction: column;
    gap: 16px;
    max-width: 520px;
    margin: 0 auto;
    animation: cross-slide 220ms var(--ease-spring) forwards;
  }

  @keyframes cross-slide {
    from {
      opacity: 0;
      transform: translate3d(var(--slide-from, 16px), 0, 0);
    }
    to {
      opacity: 1;
      transform: translate3d(0, 0, 0);
    }
  }

  .step-list {
    margin-top: 6px;
  }

  .rms-track {
    display: flex;
    align-items: center;
    gap: 4px;
    height: 44px;
    padding: 6px 12px;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--bg-surface);
  }

  .rms-bar {
    flex: 1;
    min-width: 2px;
    border-radius: 9999px;
    background: var(--border);
    transition: height 75ms ease-out, background-color 110ms ease;
  }

  .rms-bar.is-lit {
    background: var(--accent);
  }

  .key-stage {
    display: flex;
    flex-direction: column;
    gap: 14px;
    margin-top: 6px;
  }

  .key-pad {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 6px;
    width: 100%;
    padding: 38px 18px;
    border-radius: 12px;
    border: 1.5px dashed var(--border-hover);
    background: var(--bg-surface);
    cursor: pointer;
    transition: border-color 160ms ease, background-color 160ms ease;
  }

  .key-pad:hover,
  .key-pad.is-capturing {
    border-color: var(--accent);
    background: var(--accent-soft);
  }

  .key-display {
    font-family: var(--font-mono);
    font-size: 24px;
    font-weight: 600;
    color: var(--ink);
  }

  .key-hint {
    font-size: 12.5px;
    color: var(--ink-muted);
  }

  .hotkey-guide {
    display: flex;
    align-items: center;
    justify-content: center;
    flex-wrap: wrap;
    gap: 8px;
    margin: 0;
    font-size: 12.5px;
    color: var(--ink-muted);
  }

  .guide-sep {
    color: var(--border-hover);
  }

  .engine-wrap {
    margin-top: 4px;
  }

  .connect-block,
  .offline-note {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 14px 0;
    border-top: 1px solid var(--border);
    border-bottom: 1px solid var(--border);
  }

  .key-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .key-input {
    flex: 1;
  }

  .row-desc.is-ok {
    color: var(--success);
  }

  .practice-block {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .field-label {
    font-size: 12px;
    font-weight: 500;
    color: var(--ink-muted);
  }

  .practice-area {
    background: var(--bg-surface);
  }

  .onboard-model-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 10px 0;
    border-top: 1px solid var(--row-divider, var(--border));
  }

  .onboard-model-meta {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }

  .onboard-model-name {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font-size: 13.5px;
    font-weight: 500;
    color: var(--ink);
  }

  .mac-perms-box {
    margin-top: 16px;
    padding: 12px 14px;
    border-top: 1px solid var(--border);
    border-bottom: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 10px;
    text-align: left;
    max-width: 420px;
    margin-inline: auto;
  }

  .mac-perm-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }

  .mac-perm-label {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    color: var(--ink);
  }

  .mac-refresh-btn {
    align-self: flex-start;
    font-size: 12px;
    padding: 4px 0;
  }

  .onboard-foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 14px 26px;
    border-top: 1px solid var(--border);
    background: var(--bg-canvas);
  }
</style>
