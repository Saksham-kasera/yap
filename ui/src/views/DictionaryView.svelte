<script lang="ts">
  import {
    addDictionaryWord,
    importDictionaryWords,
    removeDictionaryWord,
    setIndianNamesEnabled,
    updateDictionaryWord,
    type AppStateDto,
    type DictionaryEntryDto
  } from '../lib/api';
  import Icons from '../lib/components/Icons.svelte';
  import OriginPopover from '../lib/components/OriginPopover.svelte';
  import SquashToggle from '../lib/components/SquashToggle.svelte';

  interface Props {
    appState: AppStateDto;
    onstate: (next: AppStateDto) => void;
    ontoast: (msg: string) => void;
  }

  let { appState, onstate, ontoast }: Props = $props();

  type FilterTab = 'all' | 'custom' | 'indian';
  let filter = $state<FilterTab>('all');
  let searchOpen = $state(false);
  let searchQuery = $state('');
  let sortAlpha = $state(false);
  let bannerDismissed = $state(false);

  let composerOpen = $state(false);
  let editingTerm = $state<string | null>(null);
  let termInput = $state('');
  let hintInput = $state('');

  let importOpen = $state(false);
  let importText = $state('');

  const QUICK_PILLS = ['Saksham', 'HushFlow', 'Tauri'];

  let filteredWords = $derived.by(() => {
    const q = searchQuery.trim().toLowerCase();
    let list = appState.config.dictionary.filter((entry) => {
      if (!q) return true;
      return (
        entry.term.toLowerCase().includes(q) ||
        (entry.phonetic_hint ?? '').toLowerCase().includes(q)
      );
    });
    if (sortAlpha) {
      list = [...list].sort((a, b) => a.term.localeCompare(b.term));
    }
    return list;
  });

  function hasWord(term: string): boolean {
    return appState.config.dictionary.some((d) => d.term.toLowerCase() === term.toLowerCase());
  }

  function openAdd(): void {
    editingTerm = null;
    termInput = '';
    hintInput = '';
    composerOpen = true;
  }

  function openEdit(entry: DictionaryEntryDto): void {
    editingTerm = entry.term;
    termInput = entry.term;
    hintInput = entry.phonetic_hint ?? '';
    composerOpen = true;
  }

  function closeComposer(): void {
    composerOpen = false;
    editingTerm = null;
  }

  async function handleSaveWord(evt: SubmitEvent): Promise<void> {
    evt.preventDefault();
    const term = termInput.trim();
    if (!term) return;
    const hint = hintInput.trim() || null;
    const next = editingTerm
      ? await updateDictionaryWord(editingTerm, term, hint)
      : await addDictionaryWord(term, hint);
    onstate(next);
    closeComposer();
    ontoast(editingTerm ? `Updated “${term}”` : `Added “${term}”`);
  }

  async function handleQuickAdd(term: string): Promise<void> {
    if (hasWord(term)) return;
    const next = await addDictionaryWord(term, null);
    onstate(next);
    ontoast(`Added “${term}”`);
  }

  async function handleRemoveWord(term: string): Promise<void> {
    const next = await removeDictionaryWord(term);
    onstate(next);
    if (editingTerm === term) closeComposer();
  }

  async function handleLexiconToggle(enabled: boolean): Promise<void> {
    const next = await setIndianNamesEnabled(enabled);
    onstate(next);
  }

  function parseImportWords(raw: string): DictionaryEntryDto[] {
    const entries: DictionaryEntryDto[] = [];
    for (const line of raw.split(/\r?\n/)) {
      const clean = line.trim();
      if (!clean) continue;
      const sepMatch = clean.match(/\s*(?:->|→)\s*/);
      if (sepMatch && sepMatch.index !== undefined) {
        const spoken = clean.slice(0, sepMatch.index).trim();
        const spelling = clean.slice(sepMatch.index + sepMatch[0].length).trim();
        if (spelling) {
          entries.push({ term: spelling, phonetic_hint: spoken || null });
        }
      } else {
        entries.push({ term: clean, phonetic_hint: null });
      }
    }
    return entries;
  }

  async function handleImportSubmit(evt: SubmitEvent): Promise<void> {
    evt.preventDefault();
    const entries = parseImportWords(importText);
    if (entries.length === 0) {
      ontoast('Paste one word per line or "spoken -> spelling".');
      return;
    }
    const next = await importDictionaryWords(entries);
    onstate(next);
    importText = '';
    importOpen = false;
    ontoast(`Imported ${entries.length} ${entries.length === 1 ? 'word' : 'words'}`);
  }
</script>

<div class="dict-page">
  <header class="page-top">
    <h1 class="page-heading">Dictionary</h1>
    <div class="top-actions">
      <OriginPopover
        open={importOpen}
        onclose={() => (importOpen = false)}
        align="right"
        width="310px"
      >
        {#snippet trigger()}
          <button
            type="button"
            class="yap-btn yap-btn-secondary"
            onclick={() => (importOpen = !importOpen)}
            aria-expanded={importOpen}
          >
            <Icons name="upload" size={13} />
            <span>Import</span>
          </button>
        {/snippet}
        <form class="import-form" onsubmit={handleImportSubmit}>
          <label class="field-label" for="dict-import-box">
            One word per line, or spoken -&gt; spelling
          </label>
          <textarea
            id="dict-import-box"
            class="yap-textarea"
            rows="5"
            placeholder={'HushFlow\ntory -> Tauri\nSaksham'}
            bind:value={importText}
          ></textarea>
          <div class="import-actions">
            <button type="button" class="yap-btn yap-btn-ghost" onclick={() => (importOpen = false)}>
              Cancel
            </button>
            <button type="submit" class="yap-btn yap-btn-primary">Import</button>
          </div>
        </form>
      </OriginPopover>

      <button type="button" class="yap-btn yap-btn-primary" onclick={openAdd}>
        <Icons name="plus" size={13} />
        <span>Add new</span>
      </button>
    </div>
  </header>

  <!-- Sub-bar: All | Custom | Indian names -->
  <div class="sub-bar">
    <div class="filter-tabs" role="tablist" aria-label="Filter dictionary">
      <button
        type="button"
        role="tab"
        aria-selected={filter === 'all'}
        class={['filter-tab', filter === 'all' && 'is-active']}
        onclick={() => (filter = 'all')}
      >
        All
      </button>
      <button
        type="button"
        role="tab"
        aria-selected={filter === 'custom'}
        class={['filter-tab', filter === 'custom' && 'is-active']}
        onclick={() => (filter = 'custom')}
      >
        Custom
      </button>
      <button
        type="button"
        role="tab"
        aria-selected={filter === 'indian'}
        class={['filter-tab', filter === 'indian' && 'is-active']}
        onclick={() => (filter = 'indian')}
      >
        Indian names
      </button>
    </div>

    <div class="bar-tools">
      {#if searchOpen}
        <input
          type="search"
          class="yap-input inline-search"
          placeholder="Filter words…"
          aria-label="Filter dictionary words"
          bind:value={searchQuery}
        />
      {/if}
      <button
        type="button"
        class={['tool-icon-btn', searchOpen && 'is-active']}
        title="Search dictionary"
        aria-label="Search dictionary"
        aria-pressed={searchOpen}
        onclick={() => {
          searchOpen = !searchOpen;
          if (!searchOpen) searchQuery = '';
        }}
      >
        <Icons name="search" size={14} />
      </button>
      <button
        type="button"
        class={['tool-icon-btn', sortAlpha && 'is-active']}
        title={sortAlpha ? 'Sorted A–Z (click for added order)' : 'Sort A–Z'}
        aria-label="Toggle sort order"
        aria-pressed={sortAlpha}
        onclick={() => (sortAlpha = !sortAlpha)}
      >
        <Icons name="sort" size={14} />
      </button>
    </div>
  </div>

  <!-- Dismissible Warm Paper / Forest Pine editorial banner -->
  {#if !bannerDismissed && filter !== 'indian'}
    <div class="intro-banner">
      <button
        type="button"
        class="banner-close"
        aria-label="Dismiss banner"
        onclick={() => (bannerDismissed = true)}
      >
        <Icons name="x" size={13} />
      </button>
      <h2 class="font-editorial banner-title">Yap spells the way you do.</h2>
      <p class="banner-sub">Add names, project terms, or spellings you use every day.</p>
      <div class="banner-footer">
        <button type="button" class="yap-btn yap-btn-primary" onclick={openAdd}>
          Add new word
        </button>
        <div class="quick-pills" aria-label="Quick add examples">
          {#each QUICK_PILLS as pill (pill)}
            <button
              type="button"
              class={['quick-pill', hasWord(pill) && 'is-added']}
              disabled={hasWord(pill)}
              onclick={() => handleQuickAdd(pill)}
            >
              {#if hasWord(pill)}
                <Icons name="check" size={11} />
              {:else}
                <Icons name="plus" size={11} />
              {/if}
              <span>{pill}</span>
            </button>
          {/each}
        </div>
      </div>
    </div>
  {/if}

  <!-- Inline Add / Edit word composer -->
  {#if composerOpen}
    <form class="composer-box" onsubmit={handleSaveWord}>
      <span class="composer-heading">{editingTerm ? 'Edit word' : 'Add word'}</span>
      <div class="composer-fields">
        <div class="field-col">
          <label class="field-label" for="word-term-input">Spelling</label>
          <input
            id="word-term-input"
            type="text"
            class="yap-input"
            placeholder="e.g. HushFlow"
            bind:value={termInput}
            required
          />
        </div>
        <div class="field-col">
          <label class="field-label" for="word-hint-input">Spoken as (optional)</label>
          <input
            id="word-hint-input"
            type="text"
            class="yap-input"
            placeholder="e.g. hush flow"
            bind:value={hintInput}
          />
        </div>
      </div>
      <div class="composer-actions">
        <button type="button" class="yap-btn yap-btn-ghost" onclick={closeComposer}>
          Cancel
        </button>
        <button type="submit" class="yap-btn yap-btn-primary">
          {editingTerm ? 'Save' : 'Add word'}
        </button>
      </div>
    </form>
  {/if}

  <!-- Built-in Indian names row -->
  {#if filter === 'all' || filter === 'indian'}
    <div class="rounded-list">
      <div class="lexicon-row">
        <div class="row-meta">
          <span class="row-title tabular-nums">
            Built-in Indian names ({appState.indian_names_count.toLocaleString()})
          </span>
          <p class="row-desc">Helps spell Indian names right</p>
        </div>
        <SquashToggle
          checked={appState.config.indian_names_lexicon_enabled}
          onchange={handleLexiconToggle}
          label="Enable built-in Indian names"
        />
      </div>
    </div>
  {/if}

  <!-- Custom words rounded hairline list -->
  {#if filter === 'all' || filter === 'custom'}
    <div class="rounded-list">
      {#if filteredWords.length === 0}
        <div class="empty-row">
          {searchQuery.trim()
            ? 'No words match your search.'
            : 'No custom words yet.'}
        </div>
      {:else}
        {#each filteredWords as entry (entry.term)}
          <div class="list-row">
            <button type="button" class="row-click" onclick={() => openEdit(entry)}>
              {#if entry.phonetic_hint}
                <span class="word-hint">{entry.phonetic_hint}</span>
                <span class="word-arrow" aria-hidden="true">→</span>
              {/if}
              <span class="word-term">{entry.term}</span>
            </button>

            <div class="row-hover-actions">
              <button
                type="button"
                class="row-icon-btn"
                title="Edit word"
                aria-label="Edit {entry.term}"
                onclick={() => openEdit(entry)}
              >
                <Icons name="edit" size={14} />
              </button>
              <button
                type="button"
                class="row-icon-btn is-danger"
                title="Delete word"
                aria-label="Delete {entry.term}"
                onclick={() => handleRemoveWord(entry.term)}
              >
                <Icons name="trash" size={14} />
              </button>
            </div>
          </div>
        {/each}
      {/if}
    </div>
  {/if}
</div>

<style>
  .dict-page {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .page-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }

  .top-actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .sub-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    border-bottom: 1px solid var(--border);
  }

  .filter-tabs {
    display: flex;
    gap: 18px;
  }

  .filter-tab {
    position: relative;
    padding: 0 0 9px;
    border: 0;
    background: transparent;
    font-size: 13px;
    font-weight: 500;
    color: var(--ink-muted);
    cursor: pointer;
    transition: color 140ms ease;
  }

  .filter-tab:hover {
    color: var(--ink);
  }

  .filter-tab.is-active {
    color: var(--ink);
  }

  .filter-tab.is-active::after {
    content: '';
    position: absolute;
    left: 0;
    right: 0;
    bottom: -1px;
    height: 2px;
    background: var(--accent);
    border-radius: 2px;
  }

  .bar-tools {
    display: flex;
    align-items: center;
    gap: 4px;
    padding-bottom: 6px;
  }

  .inline-search {
    height: 28px;
    width: 170px;
    font-size: 12.5px;
  }

  .tool-icon-btn {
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

  .tool-icon-btn:hover,
  .tool-icon-btn.is-active {
    background: var(--bg-subtle);
    color: var(--ink);
  }

  /* Warm editorial intro banner (strictly warm parchment + forest pine, zero purple) */
  .intro-banner {
    position: relative;
    padding: 18px 20px;
    border-radius: 12px;
    border: 1px solid var(--border);
    background: var(--accent-soft);
  }

  .banner-close {
    position: absolute;
    top: 12px;
    right: 12px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    border: 0;
    border-radius: 9999px;
    background: transparent;
    color: var(--ink-muted);
    cursor: pointer;
  }

  .banner-close:hover {
    background: var(--bg-surface);
    color: var(--ink);
  }

  .banner-title {
    margin: 0;
    font-size: 24px;
    line-height: 1.15;
    color: var(--ink);
  }

  .banner-sub {
    margin: 4px 0 14px;
    font-size: 12.5px;
    color: var(--ink-body);
  }

  .banner-footer {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
  }

  .quick-pills {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .quick-pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 28px;
    padding: 0 10px;
    border-radius: 9999px;
    border: 1px solid var(--border);
    background: var(--bg-surface);
    color: var(--ink);
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
    transition: border-color 140ms ease, background-color 140ms ease;
  }

  .quick-pill:hover:not(:disabled) {
    border-color: var(--accent);
  }

  .quick-pill.is-added {
    opacity: 0.65;
    cursor: default;
  }

  /* Composer */
  .composer-box {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 16px 18px;
    border-radius: 12px;
    border: 1px solid var(--border);
    background: var(--bg-surface);
    animation: composer-in 180ms var(--ease-spring);
  }

  @keyframes composer-in {
    from {
      opacity: 0;
      transform: translateY(-4px);
    }
    to {
      opacity: 1;
      transform: translateY(0);
    }
  }

  .composer-heading {
    font-size: 13.5px;
    font-weight: 600;
    color: var(--ink);
  }

  .composer-fields {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
  }

  .field-col {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .field-label {
    font-size: 11.5px;
    font-weight: 500;
    color: var(--ink-muted);
  }

  .composer-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }

  /* Rounded hairline lists */
  .rounded-list {
    border-radius: 12px;
    border: 1px solid var(--border);
    background: var(--bg-surface);
    overflow: hidden;
  }

  .lexicon-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 13px 16px;
  }

  .list-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding-right: 10px;
    border-bottom: 1px solid var(--row-divider);
    transition: background-color 140ms ease;
  }

  .list-row:last-child {
    border-bottom: 0;
  }

  .list-row:hover {
    background: var(--bg-surface-soft);
  }

  .row-click {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: 1;
    min-width: 0;
    padding: 12px 0 12px 16px;
    border: 0;
    background: transparent;
    text-align: left;
    cursor: pointer;
  }

  .word-hint {
    font-size: 12.5px;
    color: var(--ink-muted);
  }

  .word-arrow {
    color: var(--accent);
  }

  .word-term {
    font-size: 13px;
    font-weight: 500;
    color: var(--ink);
  }

  .row-hover-actions {
    display: flex;
    align-items: center;
    gap: 2px;
    opacity: 0.3;
    transform: translateX(3px);
    transition: opacity 150ms ease, transform 180ms var(--ease-spring);
  }

  .list-row:hover .row-hover-actions,
  .list-row:focus-within .row-hover-actions {
    opacity: 1;
    transform: translateX(0);
  }

  .row-icon-btn {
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
  }

  .row-icon-btn:hover {
    background: var(--bg-subtle);
    color: var(--ink);
  }

  .row-icon-btn.is-danger:hover {
    background: var(--error-soft);
    color: var(--error);
  }

  .empty-row {
    padding: 24px 16px;
    text-align: center;
    font-size: 13px;
    color: var(--ink-muted);
  }

  .import-form {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .import-actions {
    display: flex;
    justify-content: flex-end;
    gap: 6px;
  }
</style>
