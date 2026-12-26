<script lang="ts">
  import {
    getAppState,
    onYapEvent,
    type AppStateDto,
    type SettingsTab,
    type ThemeMode
  } from './lib/api';
  import SettingsApp from './views/SettingsApp.svelte';
  import OnboardingApp from './views/OnboardingApp.svelte';

  const VALID_TABS: SettingsTab[] = [
    'home',
    'talk',
    'insights',
    'dictionary',
    'snippets',
    'vibe',
    'history',
    'privacy'
  ];

  function normalizeTab(raw: string | null): SettingsTab {
    if (!raw) return 'home';
    if (raw === 'words') return 'dictionary';
    return VALID_TABS.includes(raw as SettingsTab) ? (raw as SettingsTab) : 'home';
  }

  function readParams(): { view: 'settings' | 'onboarding'; tab: SettingsTab } {
    const params = new URLSearchParams(window.location.search);
    const view = params.get('view') === 'onboarding' ? 'onboarding' : 'settings';
    const tab = normalizeTab(params.get('tab'));
    return { view, tab };
  }

  const initial = readParams();
  let view = $state<'settings' | 'onboarding'>(initial.view);
  let activeTab = $state<SettingsTab>(initial.tab);
  let appState = $state<AppStateDto | null>(null);
  let systemDark = $state(
    typeof window !== 'undefined' &&
      window.matchMedia &&
      window.matchMedia('(prefers-color-scheme: dark)').matches
  );

  function resolveTheme(mode: ThemeMode): 'light' | 'dark' {
    if (mode === 'light' || mode === 'dark') return mode;
    return systemDark ? 'dark' : 'light';
  }

  $effect(() => {
    const mode = appState?.config.theme ?? 'system';
    document.documentElement.setAttribute('data-theme', resolveTheme(mode));
  });

  $effect(() => {
    if (typeof window === 'undefined' || !window.matchMedia) return;
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    const onChange = (e: MediaQueryListEvent) => {
      systemDark = e.matches;
    };
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  });

  async function refreshState(): Promise<void> {
    try {
      appState = await getAppState();
    } catch {
      // Keep current state if IPC transiently fails
    }
  }

  $effect(() => {
    void refreshState();

    let unlistenState: (() => void) | undefined;
    let unlistenNav: (() => void) | undefined;

    void onYapEvent<AppStateDto>('yap://state-changed', (next) => {
      appState = next;
    }).then((fn) => {
      unlistenState = fn;
    });

    void onYapEvent<string>('yap://navigate', (rawTab) => {
      view = 'settings';
      activeTab = normalizeTab(rawTab);
    }).then((fn) => {
      unlistenNav = fn;
    });

    return () => {
      unlistenState?.();
      unlistenNav?.();
    };
  });
</script>

{#if appState}
  {#if view === 'onboarding'}
    <OnboardingApp
      {appState}
      onstate={(next) => (appState = next)}
    />
  {:else}
    <SettingsApp
      {appState}
      {activeTab}
      ontabchange={(tab) => (activeTab = tab)}
      onstate={(next) => (appState = next)}
      onrefresh={() => void refreshState()}
    />
  {/if}
{:else}
  <div class="boot-blank" aria-busy="true"></div>
{/if}

<style>
  .boot-blank {
    width: 100%;
    height: 100%;
    background: var(--bg-canvas);
  }
</style>
