<script lang="ts">
  import {
    deleteHistoryEntry,
    pasteHistoryEntry,
    searchHistory,
    undoLastDictation,
    type HistoryEntryDto
  } from '../lib/api';
  import Icons from '../lib/components/Icons.svelte';
  import SkeletonRows from '../lib/components/SkeletonRows.svelte';

  interface Props {
    ontoast: (msg: string) => void;
    oncountchange: () => void;
  }

  let { ontoast, oncountchange }: Props = $props();

  let query = $state('');
  let entries = $state<HistoryEntryDto[]>([]);
  let loading = $state(true);
  let pastedId = $state<number | null>(null);
  let deletingId = $state<number | null>(null);
  let expandedId = $state<number | null>(null);
  let debounceTimer: number | null = null;

  function load(q: string): void {
    loading = true;
    void searchHistory(q, 80)
      .then((rows) => {
        entries = rows;
      })
      .catch(() => {
        entries = [];
      })
      .finally(() => {
        loading = false;
      });
  }

  $effect(() => {
    const q = query;
    if (debounceTimer !== null) window.clearTimeout(debounceTimer);
    debounceTimer = window.setTimeout(() => load(q), q ? 120 : 0);
    return () => {
      if (debounceTimer !== null) window.clearTimeout(debounceTimer);
    };
  });

  function formatTime(epochMs: number): string {
    const diff = Date.now() - epochMs;
    if (diff < 60_000) return 'Just now';
    const mins = Math.floor(diff / 60_000);
    if (mins < 60) return `${mins}m ago`;
    const hrs = Math.floor(mins / 60);
    if (hrs < 24) return `${hrs}h ago`;
    const d = new Date(epochMs);
    return d.toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
  }

  function formatDuration(ms: number): string {
    return `${(ms / 1000).toFixed(1)}s`;
  }

  async function handlePaste(id: number): Promise<void> {
    const res = await pasteHistoryEntry(id);
    if (res.ok) {
      pastedId = id;
      window.setTimeout(() => {
        if (pastedId === id) pastedId = null;
      }, 1400);
    }
    ontoast(res.label);
  }

  async function handleUndo(): Promise<void> {
    const res = await undoLastDictation();
    ontoast(res.label);
  }

  async function handleDelete(id: number): Promise<void> {
    deletingId = id;
    window.setTimeout(async () => {
      const ok = await deleteHistoryEntry(id);
      if (ok) {
        entries = entries.filter((e) => e.id !== id);
        oncountchange();
        ontoast('Entry deleted');
      }
      if (deletingId === id) deletingId = null;
    }, 180);
  }
</script>

<div class="history-page">
  <header class="page-head">
    <h1 class="page-heading">History</h1>
  </header>

  <div class="toolbar">
    <div class="search-wrap">
      <Icons name="search" size={14} class="search-icon" />
      <input
        type="search"
        class="search-input"
        placeholder="Search past dictations…"
        aria-label="Search dictation history"
        bind:value={query}
      />
    </div>
    <button type="button" class="yap-btn yap-btn-secondary" onclick={handleUndo}>
      <Icons name="undo" size={13} />
      <span>Undo</span>
    </button>
  </div>

  {#if loading}
    <SkeletonRows rows={4} />
  {:else if entries.length === 0}
    <div class="empty-state">
      <p>{query.trim() ? 'No dictations match that search.' : 'No dictations yet.'}</p>
    </div>
  {:else}
    <div class="hairline-list history-list">
      {#each entries as entry (entry.id)}
        <article
          class={['hairline-row history-row', deletingId === entry.id && 'is-removing']}
        >
          <div class="entry-body">
            <div class="entry-meta">
              {#if entry.target_app}
                <span class="entry-app">{entry.target_app}</span>
              {/if}
              <span class="yap-badge yap-badge-muted">{entry.vibe}</span>
              <span class="entry-time tabular-nums">{formatTime(entry.created_at_epoch_ms)}</span>
              <span class="entry-dur tabular-nums">{formatDuration(entry.duration_ms)}</span>
            </div>
            <button
              type="button"
              class={['entry-text-btn', expandedId === entry.id && 'is-expanded']}
              onclick={() => (expandedId = expandedId === entry.id ? null : entry.id)}
            >
              <span class="entry-text" data-selectable="true">{entry.text}</span>
            </button>
          </div>

          <div class="entry-actions">
            <button
              type="button"
              class={['yap-btn yap-btn-secondary action-sm', pastedId === entry.id && 'is-done']}
              onclick={() => handlePaste(entry.id)}
            >
              {#if pastedId === entry.id}
                <Icons name="check" size={13} animated={true} />
                <span>Pasted</span>
              {:else}
                <Icons name="paste" size={13} />
                <span>Paste</span>
              {/if}
            </button>
            <button
              type="button"
              class="icon-btn"
              title="Delete entry"
              aria-label="Delete transcript"
              onclick={() => handleDelete(entry.id)}
            >
              <Icons name="trash" size={14} />
            </button>
          </div>
        </article>
      {/each}
    </div>
  {/if}
</div>

<style>
  .history-page {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .toolbar {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .search-wrap {
    position: relative;
    display: flex;
    align-items: center;
    flex: 1;
    height: 34px;
    padding: 0 11px;
    gap: 8px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border);
    background: var(--bg-surface);
    color: var(--ink-muted);
    transition: border-color 140ms ease;
  }

  .search-wrap:focus-within {
    border-color: var(--accent);
  }

  .search-input {
    width: 100%;
    border: 0;
    background: transparent;
    color: var(--ink);
    font-size: 13px;
    outline: none;
  }

  .history-row {
    align-items: flex-start;
    gap: 14px;
    padding: 14px 6px;
    margin: 0 -6px;
    border-radius: 10px;
    transition:
      background-color 150ms ease,
      opacity 180ms ease,
      transform 180ms var(--ease-spring);
  }

  .history-row:hover {
    background: rgba(42, 40, 37, 0.03);
  }

  :global(html[data-theme="dark"]) .history-row:hover {
    background: rgba(242, 239, 233, 0.035);
  }

  .history-row.is-removing {
    opacity: 0;
    transform: translateX(-10px) scale(0.985);
    pointer-events: none;
  }

  .entry-body {
    flex: 1;
    min-width: 0;
  }

  .entry-meta {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    margin-bottom: 5px;
    font-size: 11.5px;
  }

  .entry-app {
    font-weight: 500;
    color: var(--ink);
    font-family: var(--font-mono);
  }

  .entry-time,
  .entry-dur {
    color: var(--ink-muted);
  }

  .entry-text-btn {
    display: block;
    width: 100%;
    border: 0;
    padding: 0;
    background: transparent;
    text-align: left;
    cursor: pointer;
  }

  .entry-text {
    display: -webkit-box;
    line-clamp: 3;
    -webkit-line-clamp: 3;
    -webkit-box-orient: vertical;
    overflow: hidden;
    font-size: 13px;
    line-height: 1.5;
    color: var(--ink-body);
  }

  .entry-text-btn.is-expanded .entry-text {
    display: block;
    overflow: visible;
  }

  .entry-actions {
    display: flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
    opacity: 0.72;
    transform: translateX(3px);
    transition: opacity 160ms ease, transform 180ms var(--ease-spring);
  }

  .history-row:hover .entry-actions,
  .history-row:focus-within .entry-actions {
    opacity: 1;
    transform: translateX(0);
  }

  .action-sm {
    height: 28px;
    padding: 0 10px;
    font-size: 12px;
  }

  .action-sm.is-done {
    border-color: var(--success);
    color: var(--success);
  }

  .icon-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: var(--ink-muted);
    cursor: pointer;
    transition: background-color 140ms ease, color 140ms ease;
  }

  .icon-btn:hover {
    background: var(--error-soft);
    color: var(--error);
  }

  .empty-state {
    padding: 36px 24px;
    text-align: center;
    border-radius: 16px;
    background: var(--bg-panel);
    color: var(--ink-muted);
    font-size: 13px;
  }

  .empty-state p {
    margin: 0;
  }
</style>
