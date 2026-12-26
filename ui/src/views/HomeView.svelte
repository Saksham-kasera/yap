<script lang="ts">
  import {
    getInsights,
    pasteHistoryEntry,
    previewNotch,
    searchHistory,
    setDisplayName,
    setVibe,
    togglePaused,
    updateTalkSettings,
    type AppStateDto,
    type DictationInsightsDto,
    type HistoryEntryDto,
    type LanguageMode,
    type SettingsTab,
    type VibePreset
  } from '../lib/api';
  import Icons from '../lib/components/Icons.svelte';

  interface Props {
    appState: AppStateDto;
    onstate: (next: AppStateDto) => void;
    onnavigate: (tab: SettingsTab) => void;
    ontoast: (msg: string) => void;
  }

  let { appState, onstate, onnavigate, ontoast }: Props = $props();

  const QUOTES = [
    'Think out loud. Let the page keep up.',
    'Speak plainly — good writing follows.',
    'Small words said clearly beat long ones typed slowly.',
    'Momentum starts with the first spoken line.',
    'Clarity comes faster when you stop editing mid-thought.',
    'Your voice already knows the rhythm of the sentence.',
    'Less friction between the idea and the cursor.',
    'Capture the rough draft in seconds, refine only what matters.',
    'Quiet tools stay out of the way until you need them.',
    'Say it once. Move on to the next thought.',
    'Write at the speed you actually think.',
    'Good notes are caught, not forced.',
    'Let the first version breathe before polishing.',
    'One hold, one breath, clean text at the cursor.'
  ];

  const UPDATES = [
    { label: 'Home dashboard', detail: 'Daily pulse, latest line & quick controls' },
    { label: 'Local Insights', detail: '20-week heatmap, WPM & Voice profile' },
    { label: 'Indian names lexicon', detail: '32,847 built-in phonetic name hints' }
  ];

  const LANG_QUICK: { id: LanguageMode; label: string }[] = [
    { id: 'auto', label: 'Auto' },
    { id: 'english', label: 'English' },
    { id: 'hinglish_roman', label: 'Hinglish' },
    { id: 'hinglish_to_english', label: 'Hinglish → EN' }
  ];

  const VIBE_QUICK: { id: VibePreset; label: string }[] = [
    { id: 'raw', label: 'Raw' },
    { id: 'clean', label: 'Clean' },
    { id: 'casual', label: 'Casual' },
    { id: 'formal', label: 'Formal' }
  ];

  let insights = $state<DictationInsightsDto | null>(null);
  let latestEntry = $state<HistoryEntryDto | null>(null);
  let pastingLatest = $state(false);
  let pastedLatest = $state(false);
  let editingName = $state(false);
  let nameDraft = $state('');

  // Smooth count-up display metrics (360ms ease-out)
  let dispStreak = $state(0);
  let dispWords = $state(0);
  let dispSaved = $state(0);

  let greeting = $derived.by(() => {
    const h = new Date().getHours();
    if (h < 12) return 'Good morning';
    if (h < 17) return 'Good afternoon';
    return 'Good evening';
  });

  let dailyQuote = $derived.by(() => {
    const now = new Date();
    const start = new Date(now.getFullYear(), 0, 0);
    const dayOfYear = Math.floor((now.getTime() - start.getTime()) / 86_400_000);
    return QUOTES[Math.abs(dayOfYear) % QUOTES.length];
  });

  let latestWord = $derived(
    appState.config.dictionary.length > 0
      ? appState.config.dictionary[appState.config.dictionary.length - 1]
      : null
  );

  let latestSnippet = $derived(
    appState.config.snippets.length > 0
      ? appState.config.snippets[appState.config.snippets.length - 1]
      : null
  );

  function animateCount(target: number, setter: (v: number) => void): void {
    const reduced =
      typeof window !== 'undefined' &&
      window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    if (reduced || target <= 0) {
      setter(target);
      return;
    }
    const start = performance.now();
    const dur = 360;
    const step = (now: number) => {
      const t = Math.min(1, (now - start) / dur);
      const eased = 1 - Math.pow(1 - t, 3);
      setter(Math.round(target * eased));
      if (t < 1) requestAnimationFrame(step);
    };
    requestAnimationFrame(step);
  }

  $effect(() => {
    void appState.history_count;
    let active = true;
    void getInsights()
      .then((data) => {
        if (!active) return;
        insights = data;
        animateCount(data.current_streak_days, (v) => (dispStreak = v));
        animateCount(data.total_words, (v) => (dispWords = v));
        animateCount(data.time_saved_minutes, (v) => (dispSaved = v));
      })
      .catch(() => {
        if (active) insights = null;
      });
    void searchHistory('', 1)
      .then((rows) => {
        if (active) latestEntry = rows[0] ?? null;
      })
      .catch(() => {
        if (active) latestEntry = null;
      });
    return () => {
      active = false;
    };
  });

  function formatRelative(epochMs: number): string {
    const diff = Date.now() - epochMs;
    if (diff < 60_000) return 'Just now';
    const mins = Math.floor(diff / 60_000);
    if (mins < 60) return `${mins}m ago`;
    const hrs = Math.floor(mins / 60);
    if (hrs < 24) return `${hrs}h ago`;
    return new Date(epochMs).toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
  }

  function startEditName(): void {
    nameDraft = appState.config.display_name ?? appState.display_name;
    editingName = true;
  }

  async function saveName(evt?: SubmitEvent): Promise<void> {
    evt?.preventDefault();
    const trimmed = nameDraft.trim();
    const next = await setDisplayName(trimmed || null);
    onstate(next);
    editingName = false;
    ontoast('Greeting updated');
  }

  async function handleTogglePause(): Promise<void> {
    const next = await togglePaused();
    onstate(next);
    ontoast(next.paused ? 'Dictation paused' : 'Dictation ready');
  }

  async function handlePasteLatest(): Promise<void> {
    if (!latestEntry || pastingLatest) return;
    pastingLatest = true;
    try {
      const res = await pasteHistoryEntry(latestEntry.id);
      if (res.ok) {
        pastedLatest = true;
        window.setTimeout(() => (pastedLatest = false), 1400);
      }
      ontoast(res.label);
    } finally {
      pastingLatest = false;
    }
  }

  async function quickLanguage(language: LanguageMode): Promise<void> {
    const next = await updateTalkSettings({ language });
    onstate(next);
  }

  async function quickVibe(vibe: VibePreset): Promise<void> {
    const next = await setVibe(vibe);
    onstate(next);
  }

  async function handlePreview(): Promise<void> {
    await previewNotch();
    ontoast('Previewing overlay');
  }
</script>

<div class="home-page">
  <!-- Greeting Header + Daily Quote + Status Controls -->
  <header class="home-head">
    <div class="greeting-col">
      {#if editingName}
        <form class="name-form" onsubmit={(e) => void saveName(e)}>
          <span class="greeting-prefix font-editorial">{greeting},</span>
          <input
            type="text"
            class="yap-input name-input"
            maxlength="48"
            placeholder="Your name"
            aria-label="Display name"
            bind:value={nameDraft}
            onkeydown={(e) => {
              if (e.key === 'Escape') editingName = false;
            }}
          />
          <button type="submit" class="yap-btn yap-btn-primary btn-xs">Save</button>
          <button
            type="button"
            class="yap-btn yap-btn-ghost btn-xs"
            onclick={() => (editingName = false)}
          >
            Cancel
          </button>
        </form>
      {:else}
        <h1 class="home-greeting font-editorial">
          {greeting},
          <button
            type="button"
            class="name-trigger"
            title="Edit name"
            onclick={startEditName}
          >
            <span>{appState.display_name}</span>
            <span class="edit-icon"><Icons name="edit" size={14} /></span>
          </button>
        </h1>
      {/if}
      <p class="daily-quote">“{dailyQuote}”</p>
    </div>

    <div class="head-pills">
      <button
        type="button"
        class="hotkey-pill"
        onclick={() => onnavigate('talk')}
        title="Change talk key"
      >
        <span>Hold</span>
        <kbd class="yap-kbd">{appState.config.hold_shortcut_display}</kbd>
      </button>
      <button
        type="button"
        class={['status-pill', appState.paused && 'is-paused']}
        onclick={() => void handleTogglePause()}
      >
        <span class="pill-dot" aria-hidden="true"></span>
        <span>{appState.paused ? 'Paused' : 'Ready'}</span>
      </button>
    </div>
  </header>

  <!-- Small Insight Pulse Box -->
  <button
    type="button"
    class="insight-pulse"
    onclick={() => onnavigate('insights')}
  >
    <div class="pulse-stats">
      <div class="pulse-item">
        <span class="pulse-label">Streak</span>
        <span class="pulse-value tabular-nums">
          {dispStreak} {dispStreak === 1 ? 'day' : 'days'}
        </span>
      </div>
      <span class="pulse-sep" aria-hidden="true"></span>
      <div class="pulse-item">
        <span class="pulse-label">Words dictated</span>
        <span class="pulse-value tabular-nums">
          {dispWords.toLocaleString()}
          {#if insights && insights.average_wpm > 0}
            <span class="pulse-sub">~{insights.average_wpm} WPM</span>
          {/if}
        </span>
      </div>
      <span class="pulse-sep" aria-hidden="true"></span>
      <div class="pulse-item">
        <span class="pulse-label">Time saved</span>
        <span class="pulse-value tabular-nums">
          {#if !insights || insights.total_words === 0}
            0 min
          {:else if insights.time_saved_minutes < 1}
            &lt; 1 min
          {:else}
            {dispSaved} min
          {/if}
        </span>
      </div>
    </div>

    <span class="pulse-cta">
      <span>Insights</span>
      <span class="glide-arrow" aria-hidden="true">→</span>
    </span>
  </button>

  <!-- Latest Line & Latest Word/Snippet -->
  <section class="latest-panel" aria-label="Recent activity">
    <div class="latest-row">
      <div class="latest-meta-bar">
        <span class="latest-label">Latest line</span>
        {#if latestEntry}
          <div class="latest-tags">
            {#if latestEntry.target_app}
              <span class="app-tag">{latestEntry.target_app}</span>
            {/if}
            <span class="yap-badge yap-badge-muted">{latestEntry.vibe}</span>
            <span class="time-tag tabular-nums">{formatRelative(latestEntry.created_at_epoch_ms)}</span>
          </div>
        {/if}
      </div>

      {#if latestEntry}
        <div class="latest-body">
          <p class="latest-text" data-selectable="true">{latestEntry.text}</p>
          <div class="latest-actions">
            <button
              type="button"
              class={['yap-btn yap-btn-secondary btn-xs', pastedLatest && 'is-done']}
              onclick={() => void handlePasteLatest()}
            >
              {#if pastedLatest}
                <Icons name="check" size={12} animated={true} />
                <span>Pasted</span>
              {:else}
                <Icons name="paste" size={12} />
                <span>Paste</span>
              {/if}
            </button>
            <button type="button" class="text-link" onclick={() => onnavigate('history')}>
              <span>History</span>
              <span class="glide-arrow" aria-hidden="true">→</span>
            </button>
          </div>
        </div>
      {:else}
        <div class="latest-empty">
          <span>Hold <kbd class="yap-kbd">{appState.config.hold_shortcut_display}</kbd> in any app to see your latest dictation here.</span>
        </div>
      {/if}
    </div>

    <div class="latest-sub-grid">
      <button type="button" class="sub-chip-row" onclick={() => onnavigate('dictionary')}>
        <div class="sub-chip-left">
          <span class="latest-label">Latest word</span>
          <span class="sub-chip-value">
            {#if latestWord}
              {latestWord.term}
            {:else}
              Add a name or term
            {/if}
          </span>
        </div>
        <span class="glide-arrow" aria-hidden="true">→</span>
      </button>

      <button type="button" class="sub-chip-row" onclick={() => onnavigate('snippets')}>
        <div class="sub-chip-left">
          <span class="latest-label">Latest snippet</span>
          <span class="sub-chip-value">
            {#if latestSnippet}
              “{latestSnippet.trigger}”
            {:else}
              Create a spoken shortcut
            {/if}
          </span>
        </div>
        <span class="glide-arrow" aria-hidden="true">→</span>
      </button>
    </div>
  </section>

  <!-- Bottom 2-Column Row: Quick Controls + Current Updates -->
  <div class="bottom-grid">
    <section class="soft-card" aria-label="Quick controls">
      <div class="card-head">
        <span class="card-title">Quick controls</span>
        <button type="button" class="text-link" onclick={() => void handlePreview()}>
          Preview overlay
        </button>
      </div>

      <div class="control-group">
        <span class="mini-label">Language</span>
        <div class="pill-wrap">
          {#each LANG_QUICK as opt (opt.id)}
            <button
              type="button"
              class={['mini-pill', appState.config.language === opt.id && 'is-active']}
              onclick={() => void quickLanguage(opt.id)}
            >
              {opt.label}
            </button>
          {/each}
        </div>
      </div>

      <div class="control-group">
        <span class="mini-label">Vibe</span>
        <div class="pill-wrap">
          {#each VIBE_QUICK as opt (opt.id)}
            <button
              type="button"
              class={['mini-pill', appState.config.vibe === opt.id && 'is-active']}
              onclick={() => void quickVibe(opt.id)}
            >
              {opt.label}
            </button>
          {/each}
        </div>
      </div>
    </section>

    <section class="soft-card" aria-label="Current updates">
      <div class="card-head">
        <span class="card-title">What’s new</span>
        <span class="yap-badge yap-badge-muted tabular-nums">v{appState.version}</span>
      </div>

      <div class="updates-list">
        {#each UPDATES as item (item.label)}
          <div class="update-row">
            <span class="update-dot" aria-hidden="true"></span>
            <div class="update-text">
              <span class="update-title">{item.label}</span>
              <span class="update-detail">{item.detail}</span>
            </div>
          </div>
        {/each}
      </div>
    </section>
  </div>
</div>

<style>
  .home-page {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .home-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 16px;
    padding-bottom: 4px;
    flex-wrap: wrap;
  }

  .greeting-col {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }

  .home-greeting {
    margin: 0;
    font-size: 31px;
    line-height: 1.1;
    color: var(--ink);
  }

  .name-trigger {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 0;
    border: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    letter-spacing: inherit;
    cursor: pointer;
    border-radius: 6px;
  }

  .edit-icon {
    display: inline-flex;
    color: var(--ink-muted);
    opacity: 0;
    transform: translateX(-3px);
    transition: opacity 150ms ease, transform 180ms var(--ease-spring);
  }

  .name-trigger:hover .edit-icon,
  .name-trigger:focus-visible .edit-icon {
    opacity: 0.9;
    transform: translateX(0);
  }

  .name-form {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
  }

  .greeting-prefix {
    font-size: 26px;
  }

  .name-input {
    width: 170px;
    height: 32px;
  }

  .daily-quote {
    margin: 2px 0 0;
    font-size: 13px;
    color: var(--ink-muted);
  }

  .head-pills {
    display: flex;
    align-items: center;
    gap: 8px;
    padding-top: 4px;
  }

  .hotkey-pill,
  .status-pill {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    height: 32px;
    padding: 0 11px;
    border-radius: 9999px;
    border: 1px solid var(--border);
    background: var(--bg-surface);
    color: var(--ink-body);
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
    transition:
      border-color 150ms ease,
      background-color 150ms ease,
      transform 120ms ease;
  }

  .hotkey-pill:hover,
  .status-pill:hover {
    border-color: var(--border-hover);
    color: var(--ink);
  }

  .hotkey-pill:active,
  .status-pill:active {
    transform: scale(0.97);
  }

  .pill-dot {
    width: 6.5px;
    height: 6.5px;
    border-radius: 50%;
    background: var(--success);
    transition: background-color 160ms ease;
  }

  .status-pill.is-paused .pill-dot {
    background: var(--ink-muted);
  }

  /* Small Insight Box */
  .insight-pulse {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 20px;
    width: 100%;
    padding: 18px 24px;
    border: 0;
    border-radius: 16px;
    background: var(--bg-panel);
    text-align: left;
    cursor: pointer;
    transition:
      transform 180ms var(--ease-spring),
      background-color 160ms ease,
      box-shadow 180ms ease;
  }

  .insight-pulse:hover {
    transform: translateY(-1px);
    background: var(--bg-subtle);
    box-shadow: 0 6px 18px rgba(42, 40, 37, 0.05);
  }

  :global(html[data-theme="dark"]) .insight-pulse:hover {
    box-shadow: 0 8px 22px rgba(0, 0, 0, 0.3);
  }

  .insight-pulse:active {
    transform: translateY(0) scale(0.995);
  }

  .pulse-stats {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 22px;
  }

  .pulse-item {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .pulse-label {
    font-size: 11.5px;
    color: var(--ink-muted);
  }

  .pulse-value {
    display: inline-flex;
    align-items: baseline;
    gap: 7px;
    font-family: var(--font-serif);
    font-size: 24px;
    line-height: 1.1;
    color: var(--ink);
  }

  .pulse-sub {
    font-family: var(--font-sans);
    font-size: 11.5px;
    color: var(--ink-muted);
  }

  .pulse-sep {
    width: 1px;
    height: 28px;
    background: var(--row-divider);
  }

  .pulse-cta,
  .text-link {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    border: 0;
    background: transparent;
    padding: 0;
    font-size: 12.5px;
    font-weight: 500;
    color: var(--ink-muted);
    cursor: pointer;
    white-space: nowrap;
    transition: color 140ms ease;
  }

  .glide-arrow {
    display: inline-block;
    transition: transform 180ms var(--ease-spring);
  }

  .insight-pulse:hover .pulse-cta,
  .text-link:hover {
    color: var(--ink);
  }

  .insight-pulse:hover .glide-arrow,
  .text-link:hover .glide-arrow,
  .sub-chip-row:hover .glide-arrow {
    transform: translateX(3px);
  }

  /* Latest Activity Panel */
  .latest-panel {
    background: var(--bg-panel);
    border-radius: 16px;
    padding: 18px 24px 10px;
  }

  .latest-row {
    padding-bottom: 16px;
    border-bottom: 1px solid var(--row-divider);
  }

  .latest-meta-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 8px;
    margin-bottom: 8px;
  }

  .latest-label {
    font-size: 11.5px;
    font-weight: 500;
    color: var(--ink-muted);
  }

  .latest-tags {
    display: inline-flex;
    align-items: center;
    gap: 7px;
  }

  .app-tag {
    font-family: var(--font-mono);
    font-size: 11.5px;
    color: var(--ink);
  }

  .time-tag {
    font-size: 11.5px;
    color: var(--ink-muted);
  }

  .latest-body {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 16px;
  }

  .latest-text {
    margin: 0;
    font-size: 13.5px;
    line-height: 1.5;
    color: var(--ink);
    display: -webkit-box;
    line-clamp: 2;
    -webkit-line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .latest-actions {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-shrink: 0;
  }

  .btn-xs {
    height: 28px;
    padding: 0 11px;
    font-size: 12px;
  }

  .btn-xs.is-done {
    border-color: var(--success);
    color: var(--success);
  }

  .latest-empty {
    font-size: 13px;
    color: var(--ink-muted);
    padding: 4px 0;
  }

  .latest-sub-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
  }

  .sub-chip-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 13px 4px;
    border: 0;
    background: transparent;
    text-align: left;
    color: var(--ink-muted);
    cursor: pointer;
    transition: color 140ms ease;
  }

  .sub-chip-row:hover {
    color: var(--ink);
  }

  .sub-chip-left {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }

  .sub-chip-value {
    font-size: 13px;
    font-weight: 500;
    color: var(--ink);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  /* Bottom 2-column grid */
  .bottom-grid {
    display: grid;
    grid-template-columns: 1.12fr 0.88fr;
    gap: 14px;
  }

  .soft-card {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 18px 22px;
    border-radius: 16px;
    background: var(--bg-panel);
  }

  .card-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .card-title {
    font-size: 13px;
    font-weight: 500;
    color: var(--ink);
  }

  .control-group {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .mini-label {
    font-size: 11.5px;
    color: var(--ink-muted);
  }

  .pill-wrap {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .mini-pill {
    height: 28px;
    padding: 0 11px;
    border-radius: 9999px;
    border: 1px solid var(--border);
    background: var(--bg-surface);
    color: var(--ink-body);
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
    transition:
      background-color 140ms ease,
      border-color 140ms ease,
      color 140ms ease,
      transform 110ms ease;
  }

  .mini-pill:hover {
    border-color: var(--border-hover);
    color: var(--ink);
  }

  .mini-pill:active {
    transform: scale(0.97);
  }

  .mini-pill.is-active {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--accent-ink);
  }

  .updates-list {
    display: flex;
    flex-direction: column;
  }

  .update-row {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 9px 0;
    border-bottom: 1px solid var(--row-divider);
  }

  .update-row:last-child {
    border-bottom: 0;
    padding-bottom: 0;
  }

  .update-dot {
    width: 6px;
    height: 6px;
    margin-top: 6px;
    border-radius: 50%;
    background: var(--accent);
    flex-shrink: 0;
  }

  .update-text {
    display: flex;
    flex-direction: column;
    gap: 1px;
  }

  .update-title {
    font-size: 12.5px;
    font-weight: 500;
    color: var(--ink);
  }

  .update-detail {
    font-size: 11.5px;
    color: var(--ink-muted);
  }

  @media (max-width: 720px) {
    .bottom-grid,
    .latest-sub-grid {
      grid-template-columns: 1fr;
    }
    .pulse-sep {
      display: none;
    }
  }
</style>
