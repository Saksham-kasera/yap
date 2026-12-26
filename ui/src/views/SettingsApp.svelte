<script lang="ts">
  import {
    openOnboarding,
    updateTalkSettings,
    type AppStateDto,
    type SettingsTab,
    type ThemeMode
  } from '../lib/api';
  import GlideTabs, { type GlideTabItem } from '../lib/components/GlideTabs.svelte';
  import Icons from '../lib/components/Icons.svelte';
  import TalkView from './TalkView.svelte';
  import HomeView from './HomeView.svelte';
  import InsightsView from './InsightsView.svelte';
  import DictionaryView from './DictionaryView.svelte';
  import SnippetsView from './SnippetsView.svelte';
  import VibeView from './VibeView.svelte';
  import HistoryView from './HistoryView.svelte';
  import PrivacyView from './PrivacyView.svelte';

  interface Props {
    appState: AppStateDto;
    activeTab: SettingsTab;
    ontabchange: (tab: SettingsTab) => void;
    onstate: (next: AppStateDto) => void;
    onrefresh: () => void;
  }

  let { appState, activeTab, ontabchange, onstate, onrefresh }: Props = $props();

  const PRIMARY_ITEMS: GlideTabItem[] = [
    { id: 'home', label: 'Home', icon: 'home' },
    { id: 'insights', label: 'Insights', icon: 'insights' },
    { id: 'dictionary', label: 'Dictionary', icon: 'dictionary' },
    { id: 'snippets', label: 'Snippets', icon: 'snippets' },
    { id: 'vibe', label: 'Vibe', icon: 'style' },
    { id: 'history', label: 'History', icon: 'history' }
  ];

  const PRIMARY_IDS = new Set<string>(PRIMARY_ITEMS.map((item) => item.id));

  const TAB_ORDER: SettingsTab[] = [
    'home',
    'insights',
    'dictionary',
    'snippets',
    'vibe',
    'history',
    'talk',
    'privacy'
  ];

  let slideDir = $state<1 | -1>(1);
  let lastWheelTime = 0;
  let touchStartX: number | null = null;
  let toastText = $state<string | null>(null);
  let toastTimer: number | null = null;
  let utilHoverStyle = $state('opacity: 0;');
  let utilHoverActive = $state(false);

  function handleUtilHover(evt: MouseEvent, isCurrent: boolean): void {
    if (isCurrent) {
      utilHoverActive = false;
      utilHoverStyle = 'opacity: 0;';
      return;
    }
    const btn = evt.currentTarget as HTMLButtonElement;
    utilHoverActive = true;
    utilHoverStyle = `transform: translate3d(0, ${btn.offsetTop}px, 0); height: ${btn.offsetHeight}px; opacity: 1;`;
  }

  function clearUtilHover(): void {
    utilHoverActive = false;
    utilHoverStyle = 'opacity: 0;';
  }

  let themeCycleLabel = $derived(
    appState.config.theme === 'dark'
      ? 'Dark theme (click for Auto)'
      : appState.config.theme === 'light'
        ? 'Light theme (click for Dark)'
        : 'Auto theme (click for Light)'
  );

  function showToast(msg: string): void {
    toastText = msg;
    if (toastTimer !== null) window.clearTimeout(toastTimer);
    toastTimer = window.setTimeout(() => {
      toastText = null;
    }, 2200);
  }

  function switchTab(id: string): void {
    const nextTab = id as SettingsTab;
    if (!TAB_ORDER.includes(nextTab) || nextTab === activeTab) return;
    slideDir = TAB_ORDER.indexOf(nextTab) > TAB_ORDER.indexOf(activeTab) ? 1 : -1;
    ontabchange(nextTab);
  }

  function stepTab(delta: 1 | -1): void {
    const idx = TAB_ORDER.indexOf(activeTab);
    const nextIdx = idx + delta;
    if (nextIdx < 0 || nextIdx >= TAB_ORDER.length) return;
    slideDir = delta;
    ontabchange(TAB_ORDER[nextIdx]);
  }

  async function cycleTheme(): Promise<void> {
    const order: ThemeMode[] = ['light', 'dark', 'system'];
    const nextIdx = (order.indexOf(appState.config.theme) + 1) % order.length;
    const theme = order[nextIdx];
    const next = await updateTalkSettings({ theme });
    onstate(next);
    showToast(theme === 'system' ? 'Theme: Auto' : `Theme: ${theme === 'dark' ? 'Dark' : 'Light'}`);
  }

  function handleWindowKeydown(evt: KeyboardEvent): void {
    if (!evt.altKey || evt.ctrlKey || evt.metaKey) return;
    if (evt.key === 'ArrowRight') {
      evt.preventDefault();
      stepTab(1);
    } else if (evt.key === 'ArrowLeft') {
      evt.preventDefault();
      stepTab(-1);
    }
  }

  function handleWheel(evt: WheelEvent): void {
    if (Math.abs(evt.deltaX) < 34 || Math.abs(evt.deltaX) <= Math.abs(evt.deltaY)) return;
    const now = Date.now();
    if (now - lastWheelTime < 320) return;
    lastWheelTime = now;
    stepTab(evt.deltaX > 0 ? 1 : -1);
  }

  function handleTouchStart(evt: TouchEvent): void {
    touchStartX = evt.touches[0]?.clientX ?? null;
  }

  function handleTouchEnd(evt: TouchEvent): void {
    if (touchStartX === null) return;
    const endX = evt.changedTouches[0]?.clientX ?? touchStartX;
    const dx = endX - touchStartX;
    touchStartX = null;
    if (Math.abs(dx) < 56) return;
    stepTab(dx < 0 ? 1 : -1);
  }
</script>

<svelte:window onkeydown={handleWindowKeydown} />

<div class="settings-shell">
  <aside class="sidebar" aria-label="Yap navigation">
    <div class="brand-row">
      <Icons name="yap" size={24} />
      <span class="brand-name font-editorial">{appState.app_name}</span>
      <span
        class={['status-dot', appState.paused && 'is-paused']}
        title={appState.paused ? 'Paused' : 'Ready'}
        aria-label={appState.paused ? 'Paused' : 'Ready'}
      ></span>
    </div>

    <div class="nav-wrap yap-scroll">
      <GlideTabs
        items={PRIMARY_ITEMS}
        value={PRIMARY_IDS.has(activeTab) ? activeTab : ''}
        onchange={switchTab}
        orientation="vertical"
        ariaLabel="Main sections"
        roleMode="tablist"
      />
    </div>

    {#if !appState.has_api_key}
      <div class="setup-card">
        <span class="setup-title">Finish setup</span>
        <p class="setup-desc">Add your API key to start dictating.</p>
        <button type="button" class="setup-btn" onclick={() => void openOnboarding()}>
          Open setup
        </button>
      </div>
    {/if}

    <div
      class="utility-nav"
      role="group"
      aria-label="Preferences and help"
      onmouseleave={clearUtilHover}
    >
      <span
        class={['util-hover-pill', utilHoverActive && 'is-visible']}
        style={utilHoverStyle}
        aria-hidden="true"
      ></span>
      <button
        type="button"
        class={['sidebar-link', activeTab === 'talk' && 'is-active']}
        onclick={() => switchTab('talk')}
        onmouseenter={(e) => handleUtilHover(e, activeTab === 'talk')}
      >
        <span class="link-icon"><Icons name="settings" size={15} /></span>
        <span>Settings</span>
      </button>
      <button
        type="button"
        class={['sidebar-link', activeTab === 'privacy' && 'is-active']}
        onclick={() => switchTab('privacy')}
        onmouseenter={(e) => handleUtilHover(e, activeTab === 'privacy')}
      >
        <span class="link-icon"><Icons name="privacy" size={15} /></span>
        <span>Privacy</span>
      </button>
      <button
        type="button"
        class="sidebar-link"
        onclick={() => void openOnboarding()}
        onmouseenter={(e) => handleUtilHover(e, false)}
      >
        <span class="link-icon"><Icons name="help" size={15} /></span>
        <span>Setup guide</span>
      </button>
    </div>

    <div class="sidebar-footer">
      <span class="version-label tabular-nums">{appState.app_name} v{appState.version}</span>
      <button
        type="button"
        class="theme-btn"
        title={themeCycleLabel}
        aria-label={themeCycleLabel}
        onclick={() => void cycleTheme()}
      >
        {#if appState.config.theme === 'dark'}
          <Icons name="moon" size={14} />
        {:else if appState.config.theme === 'light'}
          <Icons name="sun" size={14} />
        {:else}
          <Icons name="monitor" size={14} />
        {/if}
      </button>
    </div>
  </aside>

  <main
    class="content-stage yap-scroll"
    onwheel={handleWheel}
    ontouchstart={handleTouchStart}
    ontouchend={handleTouchEnd}
  >
    <div class="panel-container">
      {#key activeTab}
        <div
          class="panel-slide"
          style="--slide-from: {slideDir * 14}px;"
          role="tabpanel"
          aria-label={activeTab}
        >
          {#if activeTab === 'home'}
            <HomeView {appState} {onstate} onnavigate={switchTab} ontoast={showToast} />
          {:else if activeTab === 'talk'}
            <TalkView {appState} {onstate} ontoast={showToast} />
          {:else if activeTab === 'insights'}
            <InsightsView {appState} />
          {:else if activeTab === 'dictionary'}
            <DictionaryView {appState} {onstate} ontoast={showToast} />
          {:else if activeTab === 'snippets'}
            <SnippetsView {appState} {onstate} ontoast={showToast} />
          {:else if activeTab === 'vibe'}
            <VibeView {appState} {onstate} ontoast={showToast} />
          {:else if activeTab === 'history'}
            <HistoryView ontoast={showToast} oncountchange={onrefresh} />
          {:else if activeTab === 'privacy'}
            <PrivacyView {appState} {onstate} ontoast={showToast} oncountchange={onrefresh} />
          {/if}
        </div>
      {/key}
    </div>
  </main>

  {#if toastText}
    <div class="toast" role="status" aria-live="polite">
      {toastText}
    </div>
  {/if}
</div>

<style>
  .settings-shell {
    position: relative;
    display: flex;
    width: 100%;
    height: 100%;
    background: var(--bg-sidebar);
    overflow: hidden;
  }

  .sidebar {
    width: 212px;
    height: 100%;
    overflow: hidden;
    flex-shrink: 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 18px 12px 12px;
    background: var(--bg-sidebar);
  }

  .brand-row {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 0 10px 10px;
  }

  .brand-name {
    font-size: 21px;
    line-height: 1;
    color: var(--ink);
  }

  .status-dot {
    width: 6px;
    height: 6px;
    margin-left: auto;
    border-radius: 50%;
    background: var(--success);
  }

  .status-dot.is-paused {
    background: var(--ink-muted);
  }

  .nav-wrap {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }

  .setup-card {
    flex-shrink: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 12px;
    border-radius: 12px;
    background: var(--bg-surface);
    border: 1px solid var(--border);
  }

  .setup-title {
    font-size: 12.5px;
    font-weight: 600;
    color: var(--ink);
  }

  .setup-desc {
    margin: 0;
    font-size: 11.5px;
    line-height: 1.4;
    color: var(--ink-muted);
  }

  .setup-btn {
    margin-top: 6px;
    height: 30px;
    border: 0;
    border-radius: 8px;
    background: var(--bg-btn-soft);
    color: var(--ink);
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
    transition: background-color 140ms ease;
  }

  .setup-btn:hover {
    background: var(--bg-btn-soft-hover);
  }

  .utility-nav {
    position: relative;
    flex-shrink: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding-top: 8px;
    border-top: 1px solid var(--row-divider);
  }

  .util-hover-pill {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    pointer-events: none;
    z-index: 0;
    border-radius: 9px;
    background: rgba(42, 40, 37, 0.045);
    opacity: 0;
    transition:
      transform 210ms var(--ease-spring),
      height 190ms var(--ease-spring),
      opacity 150ms ease;
  }

  :global(html[data-theme="dark"]) .util-hover-pill {
    background: rgba(242, 239, 233, 0.055);
  }

  .sidebar-link {
    position: relative;
    z-index: 1;
    display: flex;
    align-items: center;
    gap: 9px;
    width: 100%;
    height: 34px;
    padding: 0 11px;
    border: 0;
    border-radius: 9px;
    background: transparent;
    color: var(--ink-body);
    font-size: 13px;
    font-weight: 500;
    text-align: left;
    cursor: pointer;
    transition: background-color 140ms ease, color 140ms ease, transform 120ms ease;
  }

  .link-icon {
    display: inline-flex;
    transition: transform 180ms var(--ease-spring);
  }

  .sidebar-link:hover {
    color: var(--ink);
  }

  .sidebar-link:hover .link-icon {
    transform: translateX(1.5px) scale(1.06);
  }

  .sidebar-link:active {
    transform: scale(0.985);
  }

  .sidebar-link.is-active {
    background: var(--nav-active-bg);
    color: var(--nav-active-ink);
  }

  .sidebar-footer {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 4px 6px 0;
  }

  .version-label {
    font-size: 11px;
    color: var(--ink-muted);
  }

  .theme-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    border: 1px solid var(--border);
    border-radius: 9999px;
    background: var(--bg-surface);
    color: var(--ink-body);
    cursor: pointer;
    transition: border-color 140ms ease, color 140ms ease, background-color 140ms ease;
  }

  .theme-btn:hover {
    border-color: var(--border-hover);
    color: var(--ink);
  }

  .content-stage {
    flex: 1;
    min-width: 0;
    height: calc(100% - 8px);
    margin-top: 8px;
    overflow-y: auto;
    overflow-x: hidden;
    padding: 36px 46px 40px;
    background: var(--bg-canvas);
    border-top-left-radius: 16px;
    border-top: 1px solid var(--border);
    border-left: 1px solid var(--border);
  }

  .panel-container {
    width: 100%;
    max-width: 740px;
  }

  .panel-slide {
    animation: cross-slide 220ms var(--ease-spring) forwards;
  }

  @keyframes cross-slide {
    from {
      opacity: 0;
      transform: translate3d(var(--slide-from, 14px), 0, 0);
    }
    to {
      opacity: 1;
      transform: translate3d(0, 0, 0);
    }
  }

  .toast {
    position: fixed;
    bottom: 18px;
    left: 50%;
    transform: translateX(-50%);
    z-index: 60;
    padding: 7px 14px;
    border-radius: 9999px;
    background: var(--ink);
    color: var(--bg-canvas);
    font-size: 12px;
    font-weight: 500;
    box-shadow: var(--shadow-popover);
    animation: toast-in 180ms var(--ease-spring);
  }

  @keyframes toast-in {
    from {
      opacity: 0;
      transform: translateX(-50%) translateY(6px);
    }
    to {
      opacity: 1;
      transform: translateX(-50%) translateY(0);
    }
  }

  @media (max-width: 760px) {
    .sidebar {
      width: 182px;
    }
    .content-stage {
      padding: 24px 20px;
    }
  }
</style>
