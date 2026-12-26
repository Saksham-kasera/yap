<script lang="ts">
  import {
    addDictionaryWord,
    addSnippet,
    removeDictionaryWord,
    removeSnippet,
    setIndianNamesEnabled,
    toggleSnippet,
    type AppStateDto,
    type SnippetMatchMode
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

  let wordOpen = $state(false);
  let newWord = $state('');
  let newHint = $state('');

  let snippetOpen = $state(false);
  let newTrigger = $state('');
  let newReplacement = $state('');
  let newMode = $state<SnippetMatchMode>('exact_utterance');

  async function handleAddWord(evt: SubmitEvent): Promise<void> {
    evt.preventDefault();
    const term = newWord.trim();
    if (!term) return;
    const hint = newHint.trim() || null;
    const next = await addDictionaryWord(term, hint);
    onstate(next);
    newWord = '';
    newHint = '';
    wordOpen = false;
    ontoast(`Added “${term}”`);
  }

  async function handleRemoveWord(term: string): Promise<void> {
    const next = await removeDictionaryWord(term);
    onstate(next);
  }

  async function handleLexiconToggle(enabled: boolean): Promise<void> {
    const next = await setIndianNamesEnabled(enabled);
    onstate(next);
    ontoast(enabled ? 'Indian Names Lexicon enabled' : 'Indian Names Lexicon paused');
  }

  async function handleAddSnippet(evt: SubmitEvent): Promise<void> {
    evt.preventDefault();
    const trigger = newTrigger.trim();
    const replacement = newReplacement.trim();
    if (!trigger || !replacement) return;
    const next = await addSnippet(trigger, replacement, newMode);
    onstate(next);
    newTrigger = '';
    newReplacement = '';
    newMode = 'exact_utterance';
    snippetOpen = false;
    ontoast(`Saved snippet “${trigger}”`);
  }

  async function handleToggleSnippet(trigger: string, enabled: boolean): Promise<void> {
    const next = await toggleSnippet(trigger, enabled);
    onstate(next);
  }

  async function handleRemoveSnippet(trigger: string): Promise<void> {
    const next = await removeSnippet(trigger);
    onstate(next);
    ontoast(`Removed snippet “${trigger}”`);
  }
</script>

<div class="words-page">
  <header class="page-head">
    <h1 class="page-heading">Words</h1>
    <p class="page-lead">Teach Yap spellings, names, and quick spoken phrases.</p>
  </header>

  <div class="hairline-list">
    <!-- Personal Dictionary -->
    <div class="hairline-row hairline-row-stack">
      <div class="row-top">
        <div class="row-meta">
          <span class="row-title">Personal dictionary</span>
          <p class="row-desc">Biases recognition toward your project names and acronyms.</p>
        </div>

        <OriginPopover
          open={wordOpen}
          onclose={() => (wordOpen = false)}
          align="right"
          width="270px"
        >
          {#snippet trigger()}
            <button
              type="button"
              class="yap-btn yap-btn-secondary"
              onclick={() => (wordOpen = !wordOpen)}
              aria-expanded={wordOpen}
            >
              <Icons name="plus" size={13} />
              <span>Add word</span>
            </button>
          {/snippet}
          <form class="popover-form" onsubmit={handleAddWord}>
            <label class="field-label" for="dict-term-input">Term or spelling</label>
            <input
              id="dict-term-input"
              type="text"
              class="yap-input"
              placeholder="e.g. WebView2"
              bind:value={newWord}
              required
            />
            <label class="field-label" for="dict-hint-input">Phonetic hint (optional)</label>
            <input
              id="dict-hint-input"
              type="text"
              class="yap-input"
              placeholder="e.g. web view two"
              bind:value={newHint}
            />
            <div class="popover-actions">
              <button type="button" class="yap-btn yap-btn-ghost" onclick={() => (wordOpen = false)}>
                Cancel
              </button>
              <button type="submit" class="yap-btn yap-btn-primary">Add</button>
            </div>
          </form>
        </OriginPopover>
      </div>

      <div class="word-pills" aria-label="Saved dictionary words">
        {#if appState.config.dictionary.length === 0}
          <span class="empty-inline">No custom words added yet.</span>
        {:else}
          {#each appState.config.dictionary as entry (entry.term)}
            <span class="word-pill">
              <span>{entry.term}</span>
              <button
                type="button"
                class="pill-x"
                aria-label="Remove {entry.term}"
                onclick={() => handleRemoveWord(entry.term)}
              >
                <Icons name="x" size={11} />
              </button>
            </span>
          {/each}
        {/if}
      </div>
    </div>

    <!-- Built-in Indian Names Lexicon -->
    <div class="hairline-row">
      <div class="row-meta">
        <div class="title-inline">
          <span class="row-title">Indian Names Lexicon</span>
          <span class="yap-badge tabular-nums">
            {appState.indian_names_count.toLocaleString()} names · 0 MB idle RAM
          </span>
        </div>
        <p class="row-desc">
          Local phonetic matching corrects Indian names after transcription with zero network overhead.
        </p>
      </div>

      <SquashToggle
        checked={appState.config.indian_names_lexicon_enabled}
        onchange={handleLexiconToggle}
        label="Enable built-in Indian Names Lexicon"
      />
    </div>
  </div>

  <!-- Voice Snippets -->
  <section class="snippets-section" aria-label="Voice snippets">
    <div class="section-bar">
      <h2 class="section-label">Voice snippets</h2>

      <OriginPopover
        open={snippetOpen}
        onclose={() => (snippetOpen = false)}
        align="right"
        width="310px"
      >
        {#snippet trigger()}
          <button
            type="button"
            class="yap-btn yap-btn-secondary"
            onclick={() => (snippetOpen = !snippetOpen)}
            aria-expanded={snippetOpen}
          >
            <Icons name="plus" size={13} />
            <span>Add snippet</span>
          </button>
        {/snippet}
        <form class="popover-form" onsubmit={handleAddSnippet}>
          <label class="field-label" for="sn-trigger-input">Spoken trigger</label>
          <input
            id="sn-trigger-input"
            type="text"
            class="yap-input"
            placeholder="e.g. my email"
            bind:value={newTrigger}
            required
          />
          <label class="field-label" for="sn-replace-input">Expands to</label>
          <input
            id="sn-replace-input"
            type="text"
            class="yap-input"
            placeholder="e.g. you@domain.com"
            bind:value={newReplacement}
            required
          />
          <label class="field-label" for="sn-mode-select">Match mode</label>
          <select id="sn-mode-select" class="yap-select" bind:value={newMode}>
            <option value="exact_utterance">Exact utterance</option>
            <option value="inline_phrase">Inline phrase</option>
          </select>
          <div class="popover-actions">
            <button type="button" class="yap-btn yap-btn-ghost" onclick={() => (snippetOpen = false)}>
              Cancel
            </button>
            <button type="submit" class="yap-btn yap-btn-primary">Save</button>
          </div>
        </form>
      </OriginPopover>
    </div>

    <div class="hairline-list">
      {#if appState.config.snippets.length === 0}
        <div class="empty-line">No voice snippets yet. Add a phrase to expand it automatically.</div>
      {:else}
        {#each appState.config.snippets as sn (sn.id || sn.trigger)}
          <div class="hairline-row snippet-row">
            <div class="snippet-meta">
              <div class="snippet-pair">
                <span class="snippet-trigger">“{sn.trigger}”</span>
                <span class="snippet-arrow" aria-hidden="true">→</span>
                <span class="snippet-value" data-selectable="true">{sn.replacement}</span>
              </div>
              <span class="yap-badge yap-badge-muted">
                {sn.match_mode === 'inline_phrase' ? 'Inline' : 'Exact'}
              </span>
            </div>

            <div class="snippet-controls">
              <SquashToggle
                checked={sn.enabled}
                compact={true}
                onchange={(next) => handleToggleSnippet(sn.trigger, next)}
                label="Toggle snippet {sn.trigger}"
              />
              <button
                type="button"
                class="icon-btn"
                title="Remove snippet"
                aria-label="Remove snippet {sn.trigger}"
                onclick={() => handleRemoveSnippet(sn.trigger)}
              >
                <Icons name="trash" size={14} />
              </button>
            </div>
          </div>
        {/each}
      {/if}
    </div>
  </section>
</div>

<style>
  .words-page {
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

  .word-pills {
    display: flex;
    flex-wrap: wrap;
    gap: 7px;
  }

  .word-pill {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 27px;
    padding: 0 5px 0 11px;
    border-radius: 9999px;
    border: 1px solid var(--border);
    background: var(--bg-surface);
    color: var(--ink);
    font-size: 12.5px;
    font-weight: 500;
  }

  .pill-x {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 18px;
    height: 18px;
    border: 0;
    border-radius: 9999px;
    background: transparent;
    color: var(--ink-muted);
    cursor: pointer;
    transition: background-color 130ms ease, color 130ms ease;
  }

  .pill-x:hover {
    background: var(--error-soft);
    color: var(--error);
  }

  .empty-inline {
    font-size: 12.5px;
    color: var(--ink-muted);
  }

  .snippets-section {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .section-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .snippet-row {
    padding: 12px 0;
  }

  .snippet-meta {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
    min-width: 0;
    flex: 1;
  }

  .snippet-pair {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 7px;
    font-size: 13px;
  }

  .snippet-trigger {
    font-weight: 500;
    color: var(--ink);
  }

  .snippet-arrow {
    color: var(--accent);
  }

  .snippet-value {
    font-family: var(--font-mono);
    font-size: 12px;
    color: var(--ink-body);
  }

  .snippet-controls {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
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

  .empty-line {
    padding: 16px 0;
    font-size: 12.5px;
    color: var(--ink-muted);
    border-bottom: 1px solid var(--border);
  }

  .popover-form {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .field-label {
    font-size: 11.5px;
    font-weight: 500;
    color: var(--ink-muted);
  }

  .popover-actions {
    display: flex;
    justify-content: flex-end;
    gap: 6px;
    margin-top: 4px;
  }
</style>
