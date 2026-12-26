<script lang="ts">
  import {
    addSnippet,
    importSnippets,
    removeSnippet,
    toggleSnippet,
    updateSnippet,
    type AppStateDto,
    type ImportSnippetDto,
    type SnippetMatchMode,
    type VoiceSnippetDto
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

  type FilterTab = 'all' | 'exact_utterance' | 'inline_phrase';
  let filter = $state<FilterTab>('all');
  let searchOpen = $state(false);
  let searchQuery = $state('');
  let sortAlpha = $state(false);

  let composerOpen = $state(false);
  let editingTrigger = $state<string | null>(null);
  let triggerInput = $state('');
  let replacementInput = $state('');
  let matchAnywhere = $state(false);
  let textareaEl: HTMLTextAreaElement | undefined = $state();

  let importOpen = $state(false);
  let importText = $state('');

  let filteredSnippets = $derived.by(() => {
    const q = searchQuery.trim().toLowerCase();
    let list = appState.config.snippets.filter((s) => {
      if (filter !== 'all' && s.match_mode !== filter) return false;
      if (!q) return true;
      return (
        s.trigger.toLowerCase().includes(q) ||
        s.replacement.toLowerCase().includes(q)
      );
    });
    if (sortAlpha) {
      list = [...list].sort((a, b) => a.trigger.localeCompare(b.trigger));
    }
    return list;
  });

  function openAdd(): void {
    editingTrigger = null;
    triggerInput = '';
    replacementInput = '';
    matchAnywhere = false;
    composerOpen = true;
  }

  function openEdit(sn: VoiceSnippetDto): void {
    editingTrigger = sn.trigger;
    triggerInput = sn.trigger;
    replacementInput = sn.replacement;
    matchAnywhere = sn.match_mode === 'inline_phrase';
    composerOpen = true;
  }

  function closeComposer(): void {
    composerOpen = false;
    editingTrigger = null;
  }

  function insertFormatting(kind: 'bullet' | 'num' | 'link'): void {
    const el = textareaEl;
    if (!el) return;
    const start = el.selectionStart ?? replacementInput.length;
    const end = el.selectionEnd ?? replacementInput.length;
    const before = replacementInput.slice(0, start);
    const selected = replacementInput.slice(start, end);
    const after = replacementInput.slice(end);
    const needsNewline = before.length > 0 && !before.endsWith('\n');
    let insertion = '';
    if (kind === 'bullet') {
      insertion = `${needsNewline ? '\n' : ''}• ${selected}`;
    } else if (kind === 'num') {
      insertion = `${needsNewline ? '\n' : ''}1. ${selected}`;
    } else {
      insertion = selected ? `${selected} (link)` : 'example.com';
    }
    replacementInput = (before + insertion + after).slice(0, 4000);
    window.requestAnimationFrame(() => {
      el.focus();
      const pos = Math.min(4000, start + insertion.length);
      el.setSelectionRange(pos, pos);
    });
  }

  async function handleSaveComposer(evt: SubmitEvent): Promise<void> {
    evt.preventDefault();
    const trigger = triggerInput.trim();
    const replacement = replacementInput.trim();
    if (!trigger || !replacement) return;
    const mode: SnippetMatchMode = matchAnywhere ? 'inline_phrase' : 'exact_utterance';
    const next = editingTrigger
      ? await updateSnippet(editingTrigger, trigger, replacement, mode)
      : await addSnippet(trigger, replacement, mode);
    onstate(next);
    closeComposer();
    ontoast(editingTrigger ? `Updated “${trigger}”` : `Added “${trigger}”`);
  }

  async function handleToggle(trigger: string, enabled: boolean): Promise<void> {
    const next = await toggleSnippet(trigger, enabled);
    onstate(next);
  }

  async function handleDelete(trigger: string): Promise<void> {
    const next = await removeSnippet(trigger);
    onstate(next);
    if (editingTrigger === trigger) closeComposer();
    ontoast(`Removed “${trigger}”`);
  }

  function parseImportSnippets(raw: string): ImportSnippetDto[] {
    const trimmed = raw.trim();
    if (!trimmed) return [];
    if (trimmed.startsWith('[')) {
      try {
        const parsed = JSON.parse(trimmed) as unknown;
        if (Array.isArray(parsed)) {
          return parsed
            .filter(
              (item): item is { trigger: string; replacement?: string; expansion?: string; match_mode?: string } =>
                typeof item === 'object' && item !== null && typeof (item as { trigger?: unknown }).trigger === 'string'
            )
            .map(
              (item): ImportSnippetDto => ({
                trigger: item.trigger.trim(),
                replacement: (item.replacement ?? item.expansion ?? '').trim(),
                match_mode: item.match_mode === 'inline_phrase' ? 'inline_phrase' : 'exact_utterance'
              })
            )
            .filter((item) => item.trigger.length > 0 && item.replacement.length > 0);
        }
      } catch {
        // Fall through to line parsing
      }
    }
    const entries: ImportSnippetDto[] = [];
    for (const line of trimmed.split(/\r?\n/)) {
      const clean = line.trim();
      if (!clean) continue;
      const sepMatch = clean.match(/\s*(?:->|→)\s*/);
      if (!sepMatch || sepMatch.index === undefined) continue;
      const trigger = clean.slice(0, sepMatch.index).trim();
      const replacement = clean.slice(sepMatch.index + sepMatch[0].length).trim();
      if (trigger && replacement) {
        entries.push({ trigger, replacement, match_mode: 'exact_utterance' });
      }
    }
    return entries;
  }

  async function handleImportSubmit(evt: SubmitEvent): Promise<void> {
    evt.preventDefault();
    const entries = parseImportSnippets(importText);
    if (entries.length === 0) {
      ontoast('Use "trigger -> replacement" lines or a JSON array.');
      return;
    }
    const next = await importSnippets(entries);
    onstate(next);
    importText = '';
    importOpen = false;
    ontoast(`Imported ${entries.length} ${entries.length === 1 ? 'snippet' : 'snippets'}`);
  }
</script>

<div class="snippets-page">
  <header class="page-top">
    <h1 class="page-heading">Snippets</h1>
    <div class="top-actions">
      <OriginPopover
        open={importOpen}
        onclose={() => (importOpen = false)}
        align="right"
        width="330px"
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
          <label class="field-label" for="snippet-import-box">
            Paste one per line (trigger -&gt; replacement) or JSON
          </label>
          <textarea
            id="snippet-import-box"
            class="yap-textarea"
            rows="5"
            placeholder={'my email -> you@domain.com\nintro -> Thanks for reaching out!'}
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

  <!-- Sub-bar: underline filters left | Search & Sort icons right -->
  <div class="sub-bar">
    <div class="filter-tabs" role="tablist" aria-label="Filter snippets">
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
        aria-selected={filter === 'exact_utterance'}
        class={['filter-tab', filter === 'exact_utterance' && 'is-active']}
        onclick={() => (filter = 'exact_utterance')}
      >
        Exact
      </button>
      <button
        type="button"
        role="tab"
        aria-selected={filter === 'inline_phrase'}
        class={['filter-tab', filter === 'inline_phrase' && 'is-active']}
        onclick={() => (filter = 'inline_phrase')}
      >
        Inline
      </button>
    </div>

    <div class="bar-tools">
      {#if searchOpen}
        <input
          type="search"
          class="yap-input inline-search"
          placeholder="Filter snippets…"
          aria-label="Filter snippets"
          bind:value={searchQuery}
        />
      {/if}
      <button
        type="button"
        class={['tool-icon-btn', searchOpen && 'is-active']}
        title="Search snippets"
        aria-label="Search snippets"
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
        title={sortAlpha ? 'Sorted A–Z (click for recent)' : 'Sort A–Z'}
        aria-label="Toggle sort order"
        aria-pressed={sortAlpha}
        onclick={() => (sortAlpha = !sortAlpha)}
      >
        <Icons name="sort" size={14} />
      </button>
    </div>
  </div>

  <!-- Wispr-style inline Add / Edit composer -->
  {#if composerOpen}
    <form class="composer-box" onsubmit={handleSaveComposer}>
      <div class="composer-top">
        <span class="composer-heading">{editingTrigger ? 'Edit snippet' : 'Add snippet'}</span>
        <div class="match-switch">
          <span class="match-label">Match anywhere in a sentence</span>
          <SquashToggle
            checked={matchAnywhere}
            compact={true}
            onchange={(v) => (matchAnywhere = v)}
            label="Match anywhere in a sentence"
          />
        </div>
      </div>

      <input
        type="text"
        class="yap-input trigger-input"
        placeholder="Snippet trigger (e.g. my email address)"
        aria-label="Snippet trigger"
        bind:value={triggerInput}
        required
      />

      <div class="editor-shell">
        <div class="editor-toolbar">
          <button
            type="button"
            class="fmt-btn"
            title="Bullet item"
            aria-label="Insert bullet item"
            onclick={() => insertFormatting('bullet')}
          >
            <Icons name="list-bullet" size={14} />
          </button>
          <button
            type="button"
            class="fmt-btn"
            title="Numbered item"
            aria-label="Insert numbered item"
            onclick={() => insertFormatting('num')}
          >
            <Icons name="list-num" size={14} />
          </button>
          <button
            type="button"
            class="fmt-btn"
            title="Insert link text"
            aria-label="Insert link text"
            onclick={() => insertFormatting('link')}
          >
            <Icons name="link" size={14} />
          </button>
        </div>

        <textarea
          bind:this={textareaEl}
          class="editor-area"
          rows="6"
          maxlength="4000"
          placeholder="Text to paste when you say the trigger…"
          aria-label="Snippet expansion text"
          bind:value={replacementInput}
          required
        ></textarea>

        <div class="editor-foot">
          <span class="char-count tabular-nums">{replacementInput.length}/4000</span>
        </div>
      </div>

      <div class="composer-actions">
        <button type="button" class="yap-btn yap-btn-ghost" onclick={closeComposer}>
          Cancel
        </button>
        <button type="submit" class="yap-btn yap-btn-primary">
          {editingTrigger ? 'Save' : 'Add snippet'}
        </button>
      </div>
    </form>
  {/if}

  <!-- Single rounded hairline-divided list -->
  <div class="rounded-list">
    {#if filteredSnippets.length === 0}
      <div class="empty-row">
        {searchQuery.trim()
          ? 'No snippets match your search.'
          : 'No snippets yet. Say a short phrase to expand longer text.'}
      </div>
    {:else}
      {#each filteredSnippets as sn (sn.id || sn.trigger)}
        <div class={['list-row', !sn.enabled && 'is-disabled']}>
          <button type="button" class="row-click" onclick={() => openEdit(sn)}>
            <span class="sn-trigger">{sn.trigger}</span>
            <span class="sn-arrow" aria-hidden="true">→</span>
            <span class="sn-replacement">{sn.replacement}</span>
          </button>

          <div class="row-hover-actions">
            <SquashToggle
              checked={sn.enabled}
              compact={true}
              onchange={(next) => handleToggle(sn.trigger, next)}
              label="Enable snippet {sn.trigger}"
            />
            <button
              type="button"
              class="row-icon-btn is-danger"
              title="Delete snippet"
              aria-label="Delete snippet {sn.trigger}"
              onclick={() => handleDelete(sn.trigger)}
            >
              <Icons name="trash" size={14} />
            </button>
          </div>
        </div>
      {/each}
    {/if}
  </div>
</div>

<style>
  .snippets-page {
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

  .composer-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 10px;
  }

  .composer-heading {
    font-size: 13.5px;
    font-weight: 600;
    color: var(--ink);
  }

  .match-switch {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }

  .match-label {
    font-size: 12.5px;
    color: var(--ink-muted);
  }

  .trigger-input {
    width: 100%;
  }

  .editor-shell {
    display: flex;
    flex-direction: column;
    border-radius: 9px;
    border: 1px solid var(--border);
    background: var(--bg-surface-soft);
    overflow: hidden;
  }

  .editor-shell:focus-within {
    border-color: var(--accent);
  }

  .editor-toolbar {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 5px 8px;
    border-bottom: 1px solid var(--border);
    background: var(--bg-subtle);
  }

  .fmt-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 26px;
    height: 24px;
    border: 0;
    border-radius: 5px;
    background: transparent;
    color: var(--ink-muted);
    cursor: pointer;
  }

  .fmt-btn:hover {
    background: var(--bg-surface);
    color: var(--ink);
  }

  .editor-area {
    width: 100%;
    padding: 10px 12px;
    border: 0;
    background: transparent;
    color: var(--ink);
    font-size: 13px;
    line-height: 1.5;
    resize: vertical;
    outline: none;
  }

  .editor-foot {
    display: flex;
    justify-content: flex-end;
    padding: 4px 10px 7px;
  }

  .char-count {
    font-size: 11px;
    color: var(--ink-muted);
  }

  .composer-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }

  /* Single rounded hairline-divided list */
  .rounded-list {
    border-radius: 12px;
    border: 1px solid var(--border);
    background: var(--bg-surface);
    overflow: hidden;
  }

  .list-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 0 12px 0 0;
    border-bottom: 1px solid var(--row-divider);
    transition: background-color 140ms ease;
  }

  .list-row:last-child {
    border-bottom: 0;
  }

  .list-row:hover {
    background: var(--bg-surface-soft);
  }

  .list-row.is-disabled .row-click {
    opacity: 0.5;
  }

  .row-click {
    display: flex;
    align-items: center;
    gap: 10px;
    flex: 1;
    min-width: 0;
    padding: 12px 0 12px 16px;
    border: 0;
    background: transparent;
    text-align: left;
    cursor: pointer;
  }

  .sn-trigger {
    font-size: 13px;
    font-weight: 500;
    color: var(--ink);
    white-space: nowrap;
    flex-shrink: 0;
  }

  .sn-arrow {
    color: var(--accent);
    flex-shrink: 0;
  }

  .sn-replacement {
    font-size: 12.5px;
    color: var(--ink-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    min-width: 0;
  }

  .row-hover-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    opacity: 0.35;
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

  .field-label {
    font-size: 11.5px;
    font-weight: 500;
    color: var(--ink-muted);
  }

  .import-actions {
    display: flex;
    justify-content: flex-end;
    gap: 6px;
  }
</style>
