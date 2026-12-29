<script lang="ts">
  import {
    beginHotkeyCapture,
    cancelHotkeyCapture,
    cancelLocalModelDownload,
    deleteLocalModel,
    downloadLocalModel,
    getLocalWorkerStatus,
    getMacPermissions,
    listLocalModels,
    listMicrophones,
    onYapEvent,
    openMacPermissionSettings,
    presetDisplayLabel,
    previewNotch,
    setEngineMode,
    setHotkeyPreset,
    startMicTest,
    stopMicTest,
    updateTalkSettings,
    type AppStateDto,
    type EngineMode,
    type HotkeyCapturedEvent,
    type HotkeyPreset,
    type LanguageMode,
    type LocalModelStatusDto,
    type LocalWorkerStatusDto,
    type MacPermissionsDto,
    type MicLevelEvent,
    type MicrophoneDto,
    type ModelDownloadProgressEvent,
    type OverlayStyle,
    type ThemeMode
  } from '../lib/api';
  import Icons from '../lib/components/Icons.svelte';
  import OriginPopover from '../lib/components/OriginPopover.svelte';
  import SkeletonRows from '../lib/components/SkeletonRows.svelte';

  interface Props {
    appState: AppStateDto;
    onstate: (next: AppStateDto) => void;
    ontoast: (msg: string) => void;
  }

  let { appState, onstate, ontoast }: Props = $props();

  type OpenMenu = 'key' | 'mic' | 'lang' | 'overlay' | 'model' | 'engine' | null;
  let openMenu = $state<OpenMenu>(null);
  let offlineOpen = $state(false);
  let localModels = $state<LocalModelStatusDto[]>([]);
  let workerStatus = $state<LocalWorkerStatusDto | null>(null);
  let downloadProgress = $state<Record<string, ModelDownloadProgressEvent>>({});

  const ENGINE_OPTIONS: { id: EngineMode; label: string; hint: string }[] = [
    { id: 'cloud', label: 'Cloud (Groq)', hint: 'Fastest with smart cleanup' },
    { id: 'auto_fallback', label: 'Auto fallback', hint: 'Uses offline model when Wi-Fi drops' },
    { id: 'local', label: 'Offline only', hint: 'Runs on this PC without internet' }
  ];

  let activeEngineLabel = $derived(
    ENGINE_OPTIONS.find((e) => e.id === appState.config.engine)?.label ?? 'Cloud (Groq)'
  );
  let installedModelCount = $derived(localModels.filter((m) => m.installed).length);

  let mics = $state<MicrophoneDto[]>([]);
  let loadingMics = $state(true);
  let testingMic = $state(false);
  let micLevel = $state(0);
  let capturingKey = $state(false);
  let previewingNotch = $state(false);

  const LANGUAGE_OPTIONS: { id: LanguageMode; label: string; hint?: string }[] = [
    { id: 'auto', label: 'Auto' },
    { id: 'english', label: 'English' },
    { id: 'hindi_devanagari', label: 'Hindi' },
    { id: 'hinglish_roman', label: 'Hinglish' },
    { id: 'hinglish_to_english', label: 'Hinglish → English', hint: 'Speak Hinglish, paste English' }
  ];

  const OVERLAY_OPTIONS: { id: OverlayStyle; label: string }[] = [
    { id: 'dynamic_notch', label: 'Dynamic Notch' },
    { id: 'bottom_pill', label: 'Bottom Pill' }
  ];

  const MODEL_OPTIONS: { id: string; label: string; short: string }[] = [
    { id: 'whisper-large-v3-turbo', label: 'Whisper Turbo · Faster', short: 'Whisper Turbo · Faster' },
    { id: 'whisper-large-v3', label: 'Whisper v3 · More accurate', short: 'Whisper v3 · More accurate' }
  ];

  let isMac = $derived(appState.platform === 'macos');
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

  let PRESET_LIST = $derived<{ id: HotkeyPreset; label: string }[]>([
    { id: 'right_ctrl', label: presetDisplayLabel('right_ctrl', appState.platform) },
    { id: 'right_alt', label: presetDisplayLabel('right_alt', appState.platform) },
    { id: 'right_shift', label: presetDisplayLabel('right_shift', appState.platform) },
    { id: 'f5', label: presetDisplayLabel('f5', appState.platform) },
    { id: 'ctrl_space', label: presetDisplayLabel('ctrl_space', appState.platform) }
  ]);

  let activeMicLabel = $derived(appState.config.selected_microphone ?? 'System Default');
  let activeLangLabel = $derived(
    LANGUAGE_OPTIONS.find((opt) => opt.id === appState.config.language)?.label ?? 'Auto'
  );
  let activeOverlayLabel = $derived(
    OVERLAY_OPTIONS.find((opt) => opt.id === appState.config.overlay_style)?.label ?? 'Dynamic Notch'
  );
  let activeModelLabel = $derived(
    MODEL_OPTIONS.find((opt) => opt.id === appState.config.stt_model)?.short ?? appState.config.stt_model
  );

  function toggleMenu(menu: Exclude<OpenMenu, null>): void {
    openMenu = openMenu === menu ? null : menu;
  }

  function closeMenus(): void {
    openMenu = null;
    if (capturingKey) {
      capturingKey = false;
      void cancelHotkeyCapture();
    }
  }

  $effect(() => {
    let active = true;
    loadingMics = true;
    void listMicrophones()
      .then((list) => {
        if (active) mics = list;
      })
      .catch(() => {
        if (active) mics = [];
      })
      .finally(() => {
        if (active) loadingMics = false;
      });
    return () => {
      active = false;
    };
  });

  function refreshOfflineInfo(): void {
    void listLocalModels()
      .then((list) => {
        localModels = list;
      })
      .catch(() => {
        localModels = [];
      });
    void getLocalWorkerStatus()
      .then((st) => {
        workerStatus = st;
      })
      .catch(() => {
        workerStatus = null;
      });
  }

  $effect(() => {
    void appState.config.local_model_id;
    refreshOfflineInfo();
  });

  $effect(() => {
    let unlistenMic: (() => void) | undefined;
    let unlistenKey: (() => void) | undefined;
    let unlistenDl: (() => void) | undefined;
    void onYapEvent<MicLevelEvent>('yap://mic-level', (evt) => {
      micLevel = Math.max(0, Math.min(1, evt.rms * 2.1));
    }).then((fn) => {
      unlistenMic = fn;
    });
    void onYapEvent<HotkeyCapturedEvent>('yap://hotkey-captured', (evt) => {
      capturingKey = false;
      if (!evt.cancelled && evt.display) {
        openMenu = null;
        ontoast(`Talk key set to ${evt.display}`);
      }
    }).then((fn) => {
      unlistenKey = fn;
    });
    void onYapEvent<ModelDownloadProgressEvent>('yap://model-download-progress', (evt) => {
      downloadProgress = { ...downloadProgress, [evt.model_id]: evt };
      if (evt.phase === 'ready') {
        ontoast('Offline model ready');
        refreshOfflineInfo();
      } else if (evt.phase === 'error' && evt.message) {
        ontoast(evt.message);
      } else if (evt.phase === 'cancelled') {
        refreshOfflineInfo();
      }
    }).then((fn) => {
      unlistenDl = fn;
    });
    return () => {
      unlistenMic?.();
      unlistenKey?.();
      unlistenDl?.();
      if (testingMic) void stopMicTest();
      if (capturingKey) void cancelHotkeyCapture();
    };
  });

  async function selectEngine(engine: EngineMode): Promise<void> {
    openMenu = null;
    const next = await setEngineMode(engine, null);
    onstate(next);
  }

  async function handleDownloadModel(modelId: string): Promise<void> {
    try {
      await downloadLocalModel(modelId);
    } catch {
      ontoast('Could not start download');
    }
  }

  async function handleCancelDownload(modelId: string): Promise<void> {
    await cancelLocalModelDownload(modelId);
  }

  async function handleUseModel(modelId: string): Promise<void> {
    const next = await setEngineMode(appState.config.engine, modelId);
    onstate(next);
    refreshOfflineInfo();
    ontoast('Offline model selected');
  }

  async function handleDeleteModel(modelId: string): Promise<void> {
    const next = await deleteLocalModel(modelId);
    onstate(next);
    refreshOfflineInfo();
    ontoast('Offline model deleted');
  }

  function formatProgressPct(prog: ModelDownloadProgressEvent | undefined): number {
    if (!prog || !prog.total_bytes || prog.total_bytes <= 0) return 0;
    return Math.min(100, Math.round((prog.downloaded_bytes / prog.total_bytes) * 100));
  }

  async function selectMic(deviceName: string | null): Promise<void> {
    const next = await updateTalkSettings({ selected_microphone: deviceName });
    onstate(next);
    if (testingMic) {
      await stopMicTest();
      await startMicTest(deviceName);
    }
    if (!testingMic) openMenu = null;
  }

  async function toggleMicTest(): Promise<void> {
    if (testingMic) {
      testingMic = false;
      micLevel = 0;
      await stopMicTest();
      return;
    }
    testingMic = true;
    try {
      await startMicTest(appState.config.selected_microphone);
    } catch {
      testingMic = false;
      ontoast('Could not open microphone.');
    }
  }

  async function toggleHotkeyCapture(): Promise<void> {
    if (capturingKey) {
      capturingKey = false;
      await cancelHotkeyCapture();
      return;
    }
    capturingKey = true;
    await beginHotkeyCapture();
  }

  async function choosePreset(preset: HotkeyPreset): Promise<void> {
    openMenu = null;
    if (capturingKey) {
      capturingKey = false;
      await cancelHotkeyCapture();
    }
    const next = await setHotkeyPreset(preset);
    onstate(next);
    ontoast(`Talk key set to ${next.config.hold_shortcut_display}`);
  }

  async function selectLanguage(lang: LanguageMode): Promise<void> {
    openMenu = null;
    const next = await updateTalkSettings({ language: lang });
    onstate(next);
  }

  async function selectOverlay(style: OverlayStyle): Promise<void> {
    const next = await updateTalkSettings({ overlay_style: style });
    onstate(next);
    openMenu = null;
  }

  async function selectModel(model: string): Promise<void> {
    openMenu = null;
    const next = await updateTalkSettings({ stt_model: model });
    onstate(next);
  }

  async function handleThemeChange(evt: Event): Promise<void> {
    const theme = (evt.currentTarget as HTMLSelectElement).value as ThemeMode;
    const next = await updateTalkSettings({ theme });
    onstate(next);
  }

  async function handlePreviewNotch(): Promise<void> {
    previewingNotch = true;
    try {
      await previewNotch();
      ontoast('Previewing overlay');
    } finally {
      window.setTimeout(() => {
        previewingNotch = false;
      }, 450);
    }
  }
</script>

<div class="talk-page">
  <header class="page-head">
    <h1 class="page-heading">General</h1>
  </header>

  <div class="hairline-list">
    <!-- Talk key -->
    <div class="hairline-row">
      <div class="row-meta">
        <span class="row-title">Talk key</span>
        <p class="row-desc">
          Hold <strong class="emph-value">{appState.config.hold_shortcut_display}</strong> and speak.
        </p>
      </div>

      <OriginPopover
        open={openMenu === 'key'}
        onclose={closeMenus}
        align="right"
        width="238px"
      >
        {#snippet trigger()}
          <button
            type="button"
            class="yap-btn-soft"
            aria-expanded={openMenu === 'key'}
            onclick={() => toggleMenu('key')}
          >
            Change
          </button>
        {/snippet}
        <div class="menu-stack">
          <button
            type="button"
            class={['yap-btn', capturingKey ? 'yap-btn-primary' : 'yap-btn-secondary', 'record-btn']}
            onclick={toggleHotkeyCapture}
          >
            <Icons name="keyboard" size={14} />
            <span>{capturingKey ? 'Press any key…' : 'Record Key'}</span>
          </button>

          <div class="menu-list" role="menu">
            {#each PRESET_LIST as preset (preset.id)}
              <button
                type="button"
                role="menuitem"
                class={['menu-item', appState.config.hold_shortcut_preset === preset.id && 'is-active']}
                onclick={() => choosePreset(preset.id)}
              >
                <span>{preset.label}</span>
                {#if appState.config.hold_shortcut_preset === preset.id}
                  <Icons name="check" size={13} />
                {/if}
              </button>
            {/each}
          </div>

          <p class="menu-foot-hint">Double-tap to lock · Esc to cancel</p>
        </div>
      </OriginPopover>
    </div>

    <!-- Microphone -->
    <div class="hairline-row">
      <div class="row-meta">
        <span class="row-title">Microphone</span>
        <p class="row-desc truncate-line" title={activeMicLabel}>{activeMicLabel}</p>
        {#if testingMic}
          <div class="rms-inline" aria-label="Live microphone input level">
            {#each Array.from({ length: 22 }) as _, i (i)}
              <span
                class={['rms-bar', micLevel >= ((i + 1) / 22) * 0.85 && 'is-lit']}
                style="height: {Math.round(30 + (i % 3) * 14 + (micLevel >= ((i + 1) / 22) * 0.85 ? micLevel * 44 : 0))}%;"
              ></span>
            {/each}
          </div>
        {/if}
      </div>

      <OriginPopover
        open={openMenu === 'mic'}
        onclose={() => (openMenu = null)}
        align="right"
        width="276px"
      >
        {#snippet trigger()}
          <button
            type="button"
            class="yap-btn-soft"
            aria-expanded={openMenu === 'mic'}
            onclick={() => toggleMenu('mic')}
          >
            Change
          </button>
        {/snippet}
        <div class="menu-stack">
          {#if loadingMics}
            <SkeletonRows rows={2} compact={true} />
          {:else}
            <div class="menu-list" role="menu">
              <button
                type="button"
                role="menuitem"
                class={['menu-item', appState.config.selected_microphone === null && 'is-active']}
                onclick={() => selectMic(null)}
              >
                <span class="truncate-line">System Default</span>
                {#if appState.config.selected_microphone === null}
                  <Icons name="check" size={13} />
                {/if}
              </button>
              {#each mics as mic (mic.name)}
                <button
                  type="button"
                  role="menuitem"
                  class={['menu-item', appState.config.selected_microphone === mic.name && 'is-active']}
                  onclick={() => selectMic(mic.name)}
                >
                  <span class="truncate-line">{mic.name}</span>
                  {#if appState.config.selected_microphone === mic.name}
                    <Icons name="check" size={13} />
                  {/if}
                </button>
              {/each}
            </div>
          {/if}

          <button
            type="button"
            class={['yap-btn', testingMic ? 'yap-btn-primary' : 'yap-btn-secondary', 'record-btn']}
            onclick={toggleMicTest}
          >
            <Icons name="mic" size={13} />
            <span>{testingMic ? 'Stop Mic Test' : 'Test Mic'}</span>
          </button>
        </div>
      </OriginPopover>
    </div>

    <!-- Language -->
    <div class="hairline-row">
      <div class="row-meta">
        <span class="row-title">Language</span>
        <p class="row-desc">{activeLangLabel}</p>
      </div>

      <OriginPopover
        open={openMenu === 'lang'}
        onclose={() => (openMenu = null)}
        align="right"
        width="242px"
      >
        {#snippet trigger()}
          <button
            type="button"
            class="yap-btn-soft"
            aria-expanded={openMenu === 'lang'}
            onclick={() => toggleMenu('lang')}
          >
            Change
          </button>
        {/snippet}
        <div class="menu-list" role="menu">
          {#each LANGUAGE_OPTIONS as opt (opt.id)}
            <button
              type="button"
              role="menuitem"
              class={['menu-item menu-item-tall', appState.config.language === opt.id && 'is-active']}
              onclick={() => selectLanguage(opt.id)}
            >
              <span class="menu-item-text">
                <span>{opt.label}</span>
                {#if opt.hint}
                  <span class="menu-item-sub">{opt.hint}</span>
                {/if}
              </span>
              {#if appState.config.language === opt.id}
                <Icons name="check" size={13} />
              {/if}
            </button>
          {/each}
        </div>
      </OriginPopover>
    </div>

    <!-- Overlay -->
    <div class="hairline-row">
      <div class="row-meta">
        <span class="row-title">Overlay</span>
        <p class="row-desc">{activeOverlayLabel}</p>
      </div>

      <OriginPopover
        open={openMenu === 'overlay'}
        onclose={() => (openMenu = null)}
        align="right"
        width="224px"
      >
        {#snippet trigger()}
          <button
            type="button"
            class="yap-btn-soft"
            aria-expanded={openMenu === 'overlay'}
            onclick={() => toggleMenu('overlay')}
          >
            Change
          </button>
        {/snippet}
        <div class="menu-stack">
          <div class="menu-list" role="menu">
            {#each OVERLAY_OPTIONS as opt (opt.id)}
              <button
                type="button"
                role="menuitem"
                class={['menu-item', appState.config.overlay_style === opt.id && 'is-active']}
                onclick={() => selectOverlay(opt.id)}
              >
                <span>{opt.label}</span>
                {#if appState.config.overlay_style === opt.id}
                  <Icons name="check" size={13} />
                {/if}
              </button>
            {/each}
          </div>

          <button
            type="button"
            class="yap-btn yap-btn-secondary record-btn"
            disabled={previewingNotch}
            onclick={handlePreviewNotch}
          >
            Preview overlay
          </button>
        </div>
      </OriginPopover>
    </div>

    <!-- Speech model -->
    <div class="hairline-row">
      <div class="row-meta">
        <span class="row-title">Speech model</span>
        <p class="row-desc">{activeModelLabel}</p>
      </div>

      <OriginPopover
        open={openMenu === 'model'}
        onclose={() => (openMenu = null)}
        align="right"
        width="244px"
      >
        {#snippet trigger()}
          <button
            type="button"
            class="yap-btn-soft"
            aria-expanded={openMenu === 'model'}
            onclick={() => toggleMenu('model')}
          >
            Change
          </button>
        {/snippet}
        <div class="menu-list" role="menu">
          {#each MODEL_OPTIONS as opt (opt.id)}
            <button
              type="button"
              role="menuitem"
              class={['menu-item', appState.config.stt_model === opt.id && 'is-active']}
              onclick={() => selectModel(opt.id)}
            >
              <span>{opt.label}</span>
              {#if appState.config.stt_model === opt.id}
                <Icons name="check" size={13} />
              {/if}
            </button>
          {/each}
        </div>
      </OriginPopover>
    </div>

    <!-- Speech engine -->
    <div class="hairline-row">
      <div class="row-meta">
        <span class="row-title">Speech engine</span>
        <p class="row-desc">{activeEngineLabel}</p>
      </div>

      <OriginPopover
        open={openMenu === 'engine'}
        onclose={() => (openMenu = null)}
        align="right"
        width="248px"
      >
        {#snippet trigger()}
          <button
            type="button"
            class="yap-btn-soft"
            aria-expanded={openMenu === 'engine'}
            onclick={() => toggleMenu('engine')}
          >
            Change
          </button>
        {/snippet}
        <div class="menu-list" role="menu">
          {#each ENGINE_OPTIONS as opt (opt.id)}
            <button
              type="button"
              role="menuitem"
              class={['menu-item menu-item-tall', appState.config.engine === opt.id && 'is-active']}
              onclick={() => void selectEngine(opt.id)}
            >
              <span class="menu-item-text">
                <span>{opt.label}</span>
                <span class="menu-item-sub">{opt.hint}</span>
              </span>
              {#if appState.config.engine === opt.id}
                <Icons name="check" size={13} />
              {/if}
            </button>
          {/each}
        </div>
      </OriginPopover>
    </div>

    <!-- macOS permissions (hidden on Windows) -->
    {#if isMac}
      <div class="hairline-row hairline-row-stack">
        <div class="row-meta">
          <span class="row-title">macOS Permissions</span>
          <p class="row-desc">
            Accessibility: {macPerms?.accessibility ? 'Allowed' : 'Required to paste'} ·
            Input Monitoring: {macPerms?.input_monitoring ? 'Allowed' : 'Required for talk key'}
          </p>
        </div>
        <div style="display: flex; gap: 8px; flex-wrap: wrap; margin-top: 8px;">
          <button
            type="button"
            class="yap-btn-soft"
            onclick={() => void openMacPermissionSettings('accessibility')}
          >
            Accessibility Settings
          </button>
          <button
            type="button"
            class="yap-btn-soft"
            onclick={() => void openMacPermissionSettings('input_monitoring')}
          >
            Input Monitoring Settings
          </button>
          <button type="button" class="yap-btn yap-btn-ghost" onclick={refreshMacPerms}>
            Refresh
          </button>
        </div>
      </div>
    {/if}

    <!-- Offline models -->
    <div class="hairline-row hairline-row-stack">
      <div class="offline-head">
        <div class="row-meta">
          <span class="row-title">Offline models</span>
          <p class="row-desc">
            {installedModelCount === 0
              ? 'None downloaded yet'
              : `${installedModelCount} installed`}
            {#if workerStatus?.running}
              · Loaded
            {:else if installedModelCount > 0}
              · Unloaded (auto-frees after 5m idle)
            {/if}
          </p>
        </div>
        <button
          type="button"
          class="yap-btn-soft"
          aria-expanded={offlineOpen}
          onclick={() => (offlineOpen = !offlineOpen)}
        >
          {offlineOpen ? 'Hide' : 'Manage'}
        </button>
      </div>

      {#if offlineOpen}
        <div class="models-drawer">
          {#each localModels as model (model.id)}
            {@const prog = downloadProgress[model.id]}
            {@const busy = prog && (prog.phase === 'downloading' || prog.phase === 'verifying' || prog.phase === 'extracting')}
            <div class="model-row">
              <div class="model-meta">
                <div class="model-title-line">
                  <span class="model-name">{model.name}</span>
                  {#if model.recommended}
                    <span class="yap-badge">Recommended</span>
                  {/if}
                  {#if model.active && model.installed}
                    <span class="yap-badge yap-badge-muted">Active</span>
                  {/if}
                </div>
                <span class="model-sub">
                  {model.languages_label} · ~{model.approx_size_mb} MB · {model.license}
                </span>
                {#if busy && prog}
                  <div class="dl-bar-wrap">
                    <div class="dl-bar-track">
                      <div class="dl-bar-fill" style="width: {formatProgressPct(prog)}%;"></div>
                    </div>
                    <span class="model-sub tabular-nums">
                      {prog.phase === 'verifying'
                        ? 'Checking integrity…'
                        : prog.phase === 'extracting'
                          ? 'Unpacking…'
                          : `${formatProgressPct(prog)}%`}
                    </span>
                  </div>
                {/if}
              </div>

              <div class="model-actions">
                {#if busy}
                  <button
                    type="button"
                    class="yap-btn yap-btn-ghost"
                    onclick={() => void handleCancelDownload(model.id)}
                  >
                    Cancel
                  </button>
                {:else if model.installed}
                  {#if !model.active}
                    <button
                      type="button"
                      class="yap-btn yap-btn-secondary"
                      onclick={() => void handleUseModel(model.id)}
                    >
                      Use
                    </button>
                  {/if}
                  <button
                    type="button"
                    class="yap-btn yap-btn-danger"
                    onclick={() => void handleDeleteModel(model.id)}
                  >
                    Delete
                  </button>
                {:else}
                  <button
                    type="button"
                    class="yap-btn yap-btn-secondary"
                    onclick={() => void handleDownloadModel(model.id)}
                  >
                    Download
                  </button>
                {/if}
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </div>

    <!-- Theme -->
    <div class="hairline-row">
      <div class="row-meta">
        <label class="row-title" for="talk-theme-select">Theme</label>
      </div>

      <select
        id="talk-theme-select"
        class="yap-select theme-select"
        value={appState.config.theme}
        onchange={handleThemeChange}
      >
        <option value="light">Light</option>
        <option value="system">Auto</option>
        <option value="dark">Dark</option>
      </select>
    </div>
  </div>
</div>

<style>
  .talk-page {
    display: flex;
    flex-direction: column;
    gap: 18px;
  }

  .emph-value {
    font-weight: 500;
    color: var(--ink);
  }

  .truncate-line {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .rms-inline {
    display: flex;
    align-items: center;
    gap: 3px;
    max-width: 240px;
    height: 20px;
    margin-top: 8px;
  }

  .rms-bar {
    flex: 1;
    min-width: 2px;
    border-radius: 9999px;
    background: var(--border-hover);
    transition: height 80ms ease-out, background-color 110ms ease;
  }

  .rms-bar.is-lit {
    background: var(--accent);
  }

  .theme-select {
    width: 144px;
    height: 36px;
    border-radius: 8px;
    background: var(--bg-surface);
  }

  .menu-stack {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .record-btn {
    width: 100%;
    border-radius: 8px;
  }

  .menu-list {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .menu-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    width: 100%;
    min-height: 32px;
    padding: 6px 10px;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: var(--ink-body);
    font-size: 12.5px;
    cursor: pointer;
    text-align: left;
    transition: background-color 130ms ease, color 130ms ease;
  }

  .menu-item:hover {
    background: var(--bg-subtle);
    color: var(--ink);
  }

  .menu-item.is-active {
    background: var(--accent-soft);
    color: var(--accent-soft-ink);
    font-weight: 500;
  }

  .menu-item-tall {
    align-items: center;
  }

  .menu-item-text {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }

  .menu-item-sub {
    font-size: 11px;
    font-weight: 400;
    color: var(--ink-muted);
  }

  .menu-foot-hint {
    margin: 2px 0 0;
    padding: 0 4px;
    font-size: 11px;
    color: var(--ink-muted);
  }

  .offline-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
  }

  .models-drawer {
    display: flex;
    flex-direction: column;
    border-radius: 12px;
    background: var(--bg-surface);
    border: 1px solid var(--border);
    padding: 2px 14px;
  }

  .model-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 12px 0;
    border-bottom: 1px solid var(--row-divider);
  }

  .model-row:last-child {
    border-bottom: 0;
  }

  .model-meta {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
    flex: 1;
  }

  .model-title-line {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
  }

  .model-name {
    font-size: 13px;
    font-weight: 500;
    color: var(--ink);
  }

  .model-sub {
    font-size: 11.5px;
    color: var(--ink-muted);
  }

  .model-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
  }

  .dl-bar-wrap {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 4px;
  }

  .dl-bar-track {
    width: 120px;
    height: 5px;
    border-radius: 9999px;
    background: var(--bg-subtle);
    overflow: hidden;
  }

  .dl-bar-fill {
    height: 100%;
    border-radius: 9999px;
    background: var(--accent);
    transition: width 160ms ease;
  }
</style>
