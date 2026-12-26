<script lang="ts">
  import {
    getInsights,
    type AppStateDto,
    type DictationInsightsDto,
    type HeatmapDayDto
  } from '../lib/api';
  import Icons, { type IconName } from '../lib/components/Icons.svelte';
  import SkeletonRows from '../lib/components/SkeletonRows.svelte';

  interface Props {
    appState: AppStateDto;
  }

  let { appState }: Props = $props();

  let insights = $state<DictationInsightsDto | null>(null);
  let loading = $state(true);
  let hoveredDay = $state<HeatmapDayDto | null>(null);
  let tipPos = $state<{ x: number; y: number } | null>(null);
  let heatmapWrapEl: HTMLDivElement | undefined = $state();
  let barsReady = $state(false);
  let animStreak = $state(0);
  let animWords = $state(0);
  let animWpm = $state(0);
  let animSaved = $state(0);

  function animateValue(target: number, setter: (v: number) => void): void {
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

  function showCellTip(evt: MouseEvent, day: HeatmapDayDto): void {
    hoveredDay = day;
    if (!heatmapWrapEl) return;
    const wrapRect = heatmapWrapEl.getBoundingClientRect();
    const cellRect = (evt.currentTarget as HTMLElement).getBoundingClientRect();
    tipPos = {
      x: cellRect.left - wrapRect.left + cellRect.width / 2,
      y: cellRect.top - wrapRect.top - 8
    };
  }

  function clearCellTip(): void {
    hoveredDay = null;
    tipPos = null;
  }

  const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

  const CATEGORY_ICON: Record<string, IconName> = {
    code: 'code',
    browser: 'globe',
    messages: 'message',
    email: 'mail',
    docs: 'doc',
    other: 'apps'
  };

  $effect(() => {
    void appState.history_count;
    let active = true;
    loading = true;
    void getInsights()
      .then((data) => {
        if (!active) return;
        insights = data;
        barsReady = false;
        animateValue(data.current_streak_days, (v) => (animStreak = v));
        animateValue(data.total_words, (v) => (animWords = v));
        animateValue(data.average_wpm, (v) => (animWpm = v));
        animateValue(data.time_saved_minutes, (v) => (animSaved = v));
        requestAnimationFrame(() => {
          if (active) barsReady = true;
        });
      })
      .catch(() => {
        if (active) insights = null;
      })
      .finally(() => {
        if (active) loading = false;
      });
    return () => {
      active = false;
    };
  });

  function formatDays(n: number): string {
    return `${n} ${n === 1 ? 'day' : 'days'}`;
  }

  function formatTimeSaved(mins: number, totalWords: number): string {
    if (totalWords === 0) return '0 min';
    if (mins < 1) return '< 1 min';
    if (mins >= 60) return `${(mins / 60).toFixed(1)} hrs`;
    return `${mins} min`;
  }

  function timeSavedLine(mins: number, totalWords: number): string {
    if (totalWords === 0) return 'Start speaking to watch your time add up.';
    if (mins < 5) return 'Enough time for a song.';
    if (mins < 15) return 'Enough time for a coffee.';
    if (mins < 45) return 'Enough time for a quiet walk.';
    return 'Enough time for a deep break.';
  }

  let weeks = $derived.by(() => {
    if (!insights) return [] as HeatmapDayDto[][];
    const cols: HeatmapDayDto[][] = [];
    for (let i = 0; i < insights.heatmap.length; i += 7) {
      cols.push(insights.heatmap.slice(i, i + 7));
    }
    return cols;
  });

  let monthLabels = $derived.by(() => {
    const labels: { col: number; text: string }[] = [];
    let lastMonth = -1;
    weeks.forEach((col, colIdx) => {
      const first = col[0];
      if (!first) return;
      const monthIdx = Number(first.date_ymd.slice(5, 7)) - 1;
      if (monthIdx !== lastMonth && monthIdx >= 0 && monthIdx < 12) {
        if (labels.length === 0 || colIdx - labels[labels.length - 1].col >= 3) {
          labels.push({ col: colIdx, text: MONTHS[monthIdx] });
        }
        lastMonth = monthIdx;
      }
    });
    return labels;
  });

  let profileProgress = $derived.by(() => {
    if (!insights) return 0;
    const target = Math.max(1, insights.voice_profile.unlock_target_words);
    return Math.min(100, Math.round((insights.total_words / target) * 100));
  });

  let wordsRemaining = $derived.by(() => {
    if (!insights) return 500;
    return Math.max(0, insights.voice_profile.unlock_target_words - insights.total_words);
  });
</script>

<div class="insights-page">
  <header class="insights-head">
    <h1 class="page-heading">Insights</h1>
    <div class="sub-tabs" role="tablist" aria-label="Insights scope">
      <button type="button" role="tab" aria-selected="true" class="sub-tab is-active">
        Your Yap
      </button>
    </div>
  </header>

  {#if loading}
    <SkeletonRows rows={4} />
  {:else if insights}
    <!-- Top 2-column grid: Streak + Heatmap left | Words + Time saved right -->
    <div class="top-grid">
      <section class="panel-box streak-box" aria-label="Dictation streak">
        <div class="box-head">
          <span class="box-label">Streak</span>
          <span class="box-meta tabular-nums">
            Longest: {formatDays(insights.longest_streak_days)}
          </span>
        </div>

        <div class="metric-hero tabular-nums">
          {formatDays(animStreak)}
        </div>

        <div class="heatmap-wrap" bind:this={heatmapWrapEl}>
          {#if hoveredDay && tipPos}
            <div
              class="heat-tooltip tabular-nums"
              style="left: {tipPos.x}px; top: {tipPos.y}px;"
              role="tooltip"
            >
              {hoveredDay.date_ymd} · {hoveredDay.words.toLocaleString()} words · {hoveredDay.count} {hoveredDay.count === 1 ? 'clip' : 'clips'}
            </div>
          {/if}

          <div class="heatmap-months" aria-hidden="true">
            {#each monthLabels as m (m.col)}
              <span class="month-tag" style="grid-column: {m.col + 1} / span 3;">{m.text}</span>
            {/each}
          </div>

          <div class="heatmap-grid" role="img" aria-label="20-week dictation activity heatmap">
            {#each weeks as col, cIdx (cIdx)}
              <div class="heatmap-col">
                {#each col as day (day.date_ymd)}
                  <span
                    class={['heat-cell', `lv-${day.level}`]}
                    title={`${day.date_ymd} · ${day.words} words`}
                    role="presentation"
                    onmouseenter={(e) => showCellTip(e, day)}
                    onmouseleave={clearCellTip}
                  ></span>
                {/each}
              </div>
            {/each}
          </div>

          <div class="heatmap-foot">
            <span class="heat-hover tabular-nums">
              {#if hoveredDay}
                {hoveredDay.date_ymd} · {hoveredDay.words.toLocaleString()} words
              {:else}
                Last 20 weeks
              {/if}
            </span>
            <span class="heat-legend" aria-hidden="true">
              <span>Less</span>
              <span class="heat-cell lv-0"></span>
              <span class="heat-cell lv-1"></span>
              <span class="heat-cell lv-2"></span>
              <span class="heat-cell lv-3"></span>
              <span class="heat-cell lv-4"></span>
              <span>More</span>
            </span>
          </div>
        </div>
      </section>

      <div class="right-stack">
        <section class="panel-box stat-box" aria-label="Words dictated">
          <div class="box-head">
            <span class="box-label">Words dictated</span>
            {#if insights.average_wpm > 0}
              <span class="box-meta tabular-nums">~{animWpm} WPM</span>
            {/if}
          </div>

          <div class="stat-body">
            <div>
              <div class="metric-hero tabular-nums">
                {animWords.toLocaleString()}
              </div>
              <p class="stat-sub">
                {#if insights.total_words > 0}
                  {insights.total_dictations.toLocaleString()} {insights.total_dictations === 1 ? 'dictation' : 'dictations'}
                {:else}
                  Hold <kbd class="yap-kbd">{appState.config.hold_shortcut_display}</kbd> and speak in any app
                {/if}
              </p>
            </div>

            <!-- Minimal warm line-art acoustic wave -->
            <svg class="wave-art" width="64" height="36" viewBox="0 0 64 36" fill="none" aria-hidden="true">
              <path
                d="M2 22C9 22 10 8 17 8C24 8 25 28 32 28C39 28 40 6 47 6C54 6 56 20 62 20"
                stroke="var(--accent)"
                stroke-width="1.5"
                stroke-linecap="round"
                opacity="0.55"
              />
            </svg>
          </div>
        </section>

        <section class="panel-box stat-box" aria-label="Time saved">
          <div class="box-head">
            <span class="box-label">Time saved</span>
            <span class="box-meta tabular-nums">
              {insights.total_dictations.toLocaleString()} {insights.total_dictations === 1 ? 'clip' : 'clips'}
            </span>
          </div>

          <div class="metric-hero tabular-nums">
            {formatTimeSaved(animSaved, insights.total_words)}
          </div>
          <p class="stat-sub">
            {timeSavedLine(insights.time_saved_minutes, insights.total_words)}
          </p>
        </section>
      </div>
    </div>

    <!-- Bottom section: In your dictations -->
    <section class="bottom-section" aria-label="In your dictations">
      <h2 class="section-heading">In your dictations</h2>

      <div class="bottom-grid">
        <!-- Voice Profile -->
        <div class="panel-box profile-box">
          <div class="box-head">
            <span class="box-label">Voice profile</span>
            {#if insights.voice_profile.unlocked}
              <span class="yap-badge">Active</span>
            {/if}
          </div>

          {#if !insights.voice_profile.unlocked}
            <div class="profile-locked">
              <h3 class="font-editorial unlock-title tabular-nums">
                Unlocks in {wordsRemaining.toLocaleString()} words
              </h3>
              <p class="unlock-sub">
                Keep dictating and Yap will summarize how you speak.
              </p>

              <div class="profile-rows is-muted">
                <div class="profile-row">
                  <span>Most used</span>
                  <span class="placeholder-bar"></span>
                </div>
                <div class="profile-row">
                  <span>Top phrase</span>
                  <span class="placeholder-bar bar-md"></span>
                </div>
                <div class="profile-row">
                  <span>Favorite vibe</span>
                  <span class="placeholder-bar bar-sm"></span>
                </div>
              </div>

              <div class="progress-wrap">
                <div class="progress-track">
                  <div class="progress-fill" style="width: {profileProgress}%;"></div>
                </div>
                <span class="progress-label tabular-nums">
                  {insights.total_words.toLocaleString()} of {insights.voice_profile.unlock_target_words.toLocaleString()} words
                </span>
              </div>
            </div>
          {:else}
            <div class="profile-unlocked">
              {#if insights.voice_profile.style_summary}
                <p class="font-editorial style-summary">{insights.voice_profile.style_summary}</p>
              {/if}

              <div class="profile-rows">
                <div class="profile-row">
                  <span class="row-k">Most used</span>
                  <span class="row-v">{insights.voice_profile.most_used_word ?? '—'}</span>
                </div>
                <div class="profile-row">
                  <span class="row-k">Top phrase</span>
                  <span class="row-v">{insights.voice_profile.top_phrase ?? '—'}</span>
                </div>
                <div class="profile-row">
                  <span class="row-k">Favorite vibe</span>
                  <span class="row-v">{insights.voice_profile.favorite_vibe ?? '—'}</span>
                </div>
                <div class="profile-row">
                  <span class="row-k">Favorite language</span>
                  <span class="row-v">{insights.voice_profile.favorite_language ?? '—'}</span>
                </div>
              </div>
            </div>
          {/if}
        </div>

        <!-- Apps on desktop -->
        <div class="panel-box apps-box">
          <div class="box-head">
            <span class="box-label">Apps on desktop</span>
            <span class="box-meta tabular-nums">
              {insights.unique_app_count} {insights.unique_app_count === 1 ? 'app' : 'apps'}
            </span>
          </div>

          <div class="apps-list">
            {#each insights.apps_breakdown as cat (cat.category_id)}
              <div class="app-row">
                <div class="app-left">
                  <span class="app-icon">
                    <Icons name={CATEGORY_ICON[cat.category_id] ?? 'apps'} size={14} />
                  </span>
                  <span class="app-label">{cat.label}</span>
                </div>
                <div class="app-right">
                  <div class="app-bar-track" aria-hidden="true">
                    <div
                      class={['app-bar-fill', barsReady && 'is-filled']}
                      style="width: {cat.percent}%;"
                    ></div>
                  </div>
                  <span class="app-pct tabular-nums">{cat.percent}%</span>
                </div>
              </div>
            {/each}
          </div>
        </div>
      </div>
    </section>
  {:else}
    <p class="empty-msg">Could not load insights yet.</p>
  {/if}
</div>

<style>
  .insights-page {
    display: flex;
    flex-direction: column;
    gap: 20px;
  }

  .insights-head {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .sub-tabs {
    display: flex;
    gap: 18px;
    border-bottom: 1px solid var(--border);
  }

  .sub-tab {
    position: relative;
    padding: 0 0 9px;
    border: 0;
    background: transparent;
    font-size: 13px;
    font-weight: 500;
    color: var(--ink-muted);
    cursor: pointer;
  }

  .sub-tab.is-active {
    color: var(--ink);
  }

  .sub-tab.is-active::after {
    content: '';
    position: absolute;
    left: 0;
    right: 0;
    bottom: -1px;
    height: 2px;
    background: var(--accent);
    border-radius: 2px;
  }

  .top-grid {
    display: grid;
    grid-template-columns: 1.38fr 1fr;
    gap: 12px;
  }

  .right-stack {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .panel-box {
    display: flex;
    flex-direction: column;
    padding: 16px 18px;
    border-radius: 12px;
    border: 1px solid var(--border);
    background: var(--bg-surface);
  }

  .box-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin-bottom: 8px;
  }

  .box-label {
    font-size: 12px;
    font-weight: 500;
    color: var(--ink-muted);
  }

  .box-meta {
    font-size: 11.5px;
    color: var(--ink-muted);
  }

  .metric-hero {
    font-family: var(--font-serif);
    font-weight: 400;
    font-size: 32px;
    line-height: 1.08;
    letter-spacing: -0.02em;
    color: var(--ink);
  }

  .stat-box {
    flex: 1;
    justify-content: space-between;
  }

  .stat-body {
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: 12px;
  }

  .stat-sub {
    margin: 6px 0 0;
    font-size: 12px;
    color: var(--ink-muted);
    line-height: 1.45;
  }

  .wave-art {
    flex-shrink: 0;
  }

  /* 20-week heatmap */
  .heatmap-wrap {
    position: relative;
    margin-top: 14px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .heat-tooltip {
    position: absolute;
    transform: translate(-50%, -100%);
    pointer-events: none;
    z-index: 20;
    white-space: nowrap;
    padding: 4px 9px;
    border-radius: 7px;
    background: var(--ink);
    color: var(--bg-canvas);
    font-size: 11px;
    font-weight: 500;
    box-shadow: var(--shadow-popover);
    animation: tip-pop 140ms var(--ease-spring);
  }

  @keyframes tip-pop {
    from {
      opacity: 0;
      transform: translate(-50%, calc(-100% + 4px)) scale(0.95);
    }
    to {
      opacity: 1;
      transform: translate(-50%, -100%) scale(1);
    }
  }

  .heatmap-months {
    display: grid;
    grid-template-columns: repeat(20, minmax(0, 1fr));
    gap: 3px;
    font-size: 10.5px;
    color: var(--ink-muted);
  }

  .month-tag {
    white-space: nowrap;
  }

  .heatmap-grid {
    display: grid;
    grid-template-columns: repeat(20, minmax(0, 1fr));
    gap: 3px;
  }

  .heatmap-col {
    display: grid;
    grid-template-rows: repeat(7, 1fr);
    gap: 3px;
  }

  .heat-cell {
    display: block;
    aspect-ratio: 1 / 1;
    border-radius: 3px;
    background: var(--bg-panel);
    transition: transform 120ms ease;
  }

  .heatmap-grid .heat-cell:hover {
    transform: scale(1.28);
    position: relative;
    z-index: 2;
  }

  .heat-cell.lv-0 {
    background: var(--bg-panel);
  }
  .heat-cell.lv-1 {
    background: color-mix(in srgb, var(--accent) 24%, var(--bg-panel));
  }
  .heat-cell.lv-2 {
    background: color-mix(in srgb, var(--accent) 48%, var(--bg-panel));
  }
  .heat-cell.lv-3 {
    background: color-mix(in srgb, var(--accent) 74%, var(--bg-panel));
  }
  .heat-cell.lv-4 {
    background: var(--accent);
  }

  .heatmap-foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin-top: 4px;
    font-size: 11px;
    color: var(--ink-muted);
  }

  .heat-legend {
    display: inline-flex;
    align-items: center;
    gap: 3px;
  }

  .heat-legend .heat-cell {
    width: 9px;
    height: 9px;
  }

  /* Bottom grid */
  .bottom-section {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .section-heading {
    margin: 0;
    font-size: 13px;
    font-weight: 500;
    color: var(--ink);
  }

  .bottom-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
  }

  .unlock-title {
    margin: 4px 0 0;
    font-size: 23px;
    line-height: 1.15;
  }

  .unlock-sub {
    margin: 5px 0 14px;
    font-size: 12.5px;
    color: var(--ink-muted);
  }

  .style-summary {
    margin: 4px 0 12px;
    font-size: 21px;
    line-height: 1.25;
  }

  .profile-rows {
    display: flex;
    flex-direction: column;
    border-top: 1px solid var(--border);
  }

  .profile-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 8px 0;
    border-bottom: 1px solid var(--border-subtle);
    font-size: 12.5px;
  }

  .profile-rows.is-muted .profile-row {
    color: var(--ink-muted);
  }

  .row-k {
    color: var(--ink-muted);
  }

  .row-v {
    font-weight: 500;
    color: var(--ink);
  }

  .placeholder-bar {
    width: 72px;
    height: 8px;
    border-radius: 9999px;
    background: var(--bg-subtle);
  }

  .placeholder-bar.bar-md {
    width: 96px;
  }

  .placeholder-bar.bar-sm {
    width: 56px;
  }

  .progress-wrap {
    margin-top: 14px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .progress-track {
    height: 6px;
    border-radius: 9999px;
    background: var(--bg-subtle);
    overflow: hidden;
  }

  .progress-fill {
    height: 100%;
    border-radius: 9999px;
    background: var(--accent);
    transition: width 320ms var(--ease-spring);
  }

  .progress-label {
    font-size: 11.5px;
    color: var(--ink-muted);
  }

  .apps-list {
    display: flex;
    flex-direction: column;
    margin-top: 4px;
  }

  .app-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 9px 0;
    border-bottom: 1px solid var(--border-subtle);
    font-size: 12.5px;
  }

  .app-row:last-child {
    border-bottom: 0;
  }

  .app-left {
    display: flex;
    align-items: center;
    gap: 9px;
    min-width: 0;
  }

  .app-icon {
    display: inline-flex;
    color: var(--ink-muted);
  }

  .app-label {
    color: var(--ink);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .app-right {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-shrink: 0;
  }

  .app-bar-track {
    width: 56px;
    height: 4px;
    border-radius: 9999px;
    background: var(--bg-subtle);
    overflow: hidden;
  }

  .app-bar-fill {
    height: 100%;
    border-radius: 9999px;
    background: var(--accent);
    transform-origin: left center;
    transform: scaleX(0);
    transition: transform 420ms var(--ease-spring);
  }

  .app-bar-fill.is-filled {
    transform: scaleX(1);
  }

  .app-row {
    transition: background-color 140ms ease;
    border-radius: 6px;
    padding-left: 4px;
    padding-right: 4px;
  }

  .app-row:hover {
    background: var(--bg-panel);
  }

  .app-pct {
    width: 32px;
    text-align: right;
    font-size: 12px;
    color: var(--ink-muted);
  }

  .empty-msg {
    color: var(--ink-muted);
    font-size: 13px;
  }

  @media (max-width: 720px) {
    .top-grid,
    .bottom-grid {
      grid-template-columns: 1fr;
    }
  }
</style>
