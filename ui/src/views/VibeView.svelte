<script lang="ts">
  import {
    removeAppVibe,
    setAppVibe,
    setVibe,
    type AppStateDto,
    type VibePreset
  } from '../lib/api';
  import Icons from '../lib/components/Icons.svelte';
  import OriginPopover from '../lib/components/OriginPopover.svelte';

  interface Props {
    appState: AppStateDto;
    onstate: (next: AppStateDto) => void;
    ontoast: (msg: string) => void;
  }

  let { appState, onstate, ontoast }: Props = $props();

  let addOpen = $state(false);
  let newExe = $state('');
  let newVibe = $state<VibePreset>('clean');

  const VIBES: { id: VibePreset; name: string; desc: string }[] = [
    { id: 'raw', name: 'Raw', desc: 'As spoken' },
    { id: 'clean', name: 'Clean', desc: 'Clear and natural' },
    { id: 'casual', name: 'Casual', desc: 'Relaxed for chat' },
    { id: 'formal', name: 'Formal', desc: 'Polished for email' }
  ];

  const PREVIEW_RAW =
    'um kal morning standup ke baad we should ship the build and ping Pranav';
  const PREVIEW_OUT: Record<VibePreset, string> = {
    raw: 'um kal morning standup ke baad we should ship the build and ping Pranav',
    clean: 'Tomorrow morning after standup, we should ship the build and ping Pranav.',
    casual: "Tomorrow after standup, let's ship the build and ping Pranav.",
    formal: 'Following tomorrow morning’s standup, let us ship the build and notify Pranav.'
  };

  let appRules = $derived(
    Object.entries(appState.config.per_app_vibes).sort(([a], [b]) => a.localeCompare(b))
  );

  async function selectVibe(vibe: VibePreset): Promise<void> {
    const next = await setVibe(vibe);
    onstate(next);
  }

  async function handleAddRule(evt: SubmitEvent): Promise<void> {
    evt.preventDefault();
    const exe = newExe.trim().toLowerCase();
    if (!exe) return;
    const next = await setAppVibe(exe, newVibe);
    onstate(next);
    newExe = '';
    addOpen = false;
    ontoast(`Added rule for ${exe}`);
  }

  async function handleRemoveRule(exe: string): Promise<void> {
    const next = await removeAppVibe(exe);
    onstate(next);
    ontoast(`Removed rule for ${exe}`);
  }

  function vibeLabel(vibe: string): string {
    return VIBES.find((v) => v.id === vibe)?.name ?? vibe;
  }
</script>

<div class="vibe-page">
  <header class="page-head">
    <h1 class="page-heading">Vibe</h1>
  </header>

  <div class="vibe-grid" role="radiogroup" aria-label="Default writing vibe">
    {#each VIBES as item (item.id)}
      <button
        type="button"
        role="radio"
        aria-checked={appState.config.vibe === item.id}
        class={['vibe-option', appState.config.vibe === item.id && 'is-selected']}
        onclick={() => selectVibe(item.id)}
      >
        <div class="vibe-option-top">
          <span class="vibe-name">{item.name}</span>
          <span class="vibe-dot" aria-hidden="true"></span>
        </div>
        <span class="vibe-desc">{item.desc}</span>
      </button>
    {/each}
  </div>

  <div class="preview-line" aria-live="polite">
    <span class="preview-label">Preview</span>
    <span class="preview-raw" data-selectable="true">“{PREVIEW_RAW}”</span>
    <span class="preview-arrow" aria-hidden="true">→</span>
    {#key appState.config.vibe}
      <span class="preview-after preview-swap" data-selectable="true">{PREVIEW_OUT[appState.config.vibe]}</span>
    {/key}
  </div>

  <section class="rules-section" aria-label="Per-app style">
    <div class="section-bar">
      <h2 class="section-label">Per-app style</h2>

      <OriginPopover
        open={addOpen}
        onclose={() => (addOpen = false)}
        align="right"
        width="280px"
      >
        {#snippet trigger()}
          <button
            type="button"
            class="yap-btn yap-btn-secondary"
            onclick={() => (addOpen = !addOpen)}
            aria-expanded={addOpen}
          >
            <Icons name="plus" size={13} />
            <span>Add rule</span>
          </button>
        {/snippet}
        <form class="popover-form" onsubmit={handleAddRule}>
          <label class="field-label" for="rule-exe-input">App name</label>
          <input
            id="rule-exe-input"
            type="text"
            class="yap-input"
            placeholder="e.g. whatsapp.exe"
            bind:value={newExe}
            required
          />
          <label class="field-label" for="rule-vibe-select">Vibe</label>
          <select id="rule-vibe-select" class="yap-select" bind:value={newVibe}>
            {#each VIBES as opt (opt.id)}
              <option value={opt.id}>{opt.name}</option>
            {/each}
          </select>
          <div class="popover-actions">
            <button type="button" class="yap-btn yap-btn-ghost" onclick={() => (addOpen = false)}>
              Cancel
            </button>
            <button type="submit" class="yap-btn yap-btn-primary">Save</button>
          </div>
        </form>
      </OriginPopover>
    </div>

    <div class="hairline-list">
      {#if appRules.length === 0}
        <div class="empty-line">Every app uses {vibeLabel(appState.config.vibe)}.</div>
      {:else}
        {#each appRules as [exe, vibe] (exe)}
          <div class="hairline-row rule-row">
            <span class="rule-exe">{exe}</span>
            <div class="rule-right">
              <span class="yap-badge">{vibeLabel(vibe)}</span>
              <button
                type="button"
                class="icon-btn"
                title="Remove rule"
                aria-label="Remove rule for {exe}"
                onclick={() => handleRemoveRule(exe)}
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
  .vibe-page {
    display: flex;
    flex-direction: column;
    gap: 20px;
  }

  .vibe-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 10px;
  }

  .vibe-option {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    text-align: left;
    gap: 3px;
    padding: 13px 15px;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--bg-surface);
    cursor: pointer;
    transition:
      background-color 160ms var(--ease-snap),
      border-color 160ms ease;
  }

  .vibe-option:hover {
    border-color: var(--border-hover);
    transform: translateY(-1px);
  }

  .vibe-option:active {
    transform: scale(0.99);
  }

  .vibe-option.is-selected {
    border-color: var(--accent);
    background: var(--accent-soft);
  }

  .vibe-option-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    width: 100%;
  }

  .vibe-name {
    font-size: 13.5px;
    font-weight: 600;
    color: var(--ink);
  }

  .vibe-option.is-selected .vibe-name {
    color: var(--accent-soft-ink);
  }

  .vibe-dot {
    width: 13px;
    height: 13px;
    border-radius: 9999px;
    border: 1.5px solid var(--border-hover);
  }

  .vibe-option.is-selected .vibe-dot {
    border-color: var(--accent);
    background: var(--accent);
    box-shadow: inset 0 0 0 2.5px var(--accent-soft);
  }

  .vibe-desc {
    font-size: 12px;
    color: var(--ink-muted);
  }

  .preview-line {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 8px;
    padding: 14px 20px;
    border-radius: 14px;
    background: var(--bg-panel);
    font-size: 12.5px;
    line-height: 1.5;
  }

  .preview-label {
    font-weight: 600;
    color: var(--ink-muted);
    font-size: 11.5px;
  }

  .preview-raw {
    color: var(--ink-muted);
  }

  .preview-arrow {
    color: var(--accent);
    font-weight: 600;
  }

  .preview-after {
    color: var(--ink);
    font-weight: 500;
  }

  .preview-swap {
    display: inline-block;
    animation: preview-in 210ms var(--ease-spring);
  }

  @keyframes preview-in {
    from {
      opacity: 0;
      transform: translateY(4px);
    }
    to {
      opacity: 1;
      transform: translateY(0);
    }
  }

  .rules-section {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .section-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .rule-row {
    padding: 11px 0;
  }

  .rule-exe {
    font-family: var(--font-mono);
    font-size: 12.5px;
    color: var(--ink);
  }

  .rule-right {
    display: flex;
    align-items: center;
    gap: 8px;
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
    padding: 14px 0;
    font-size: 12.5px;
    color: var(--ink-muted);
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
