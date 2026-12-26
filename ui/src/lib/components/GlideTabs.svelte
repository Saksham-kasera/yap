<script lang="ts">
  import { tick } from 'svelte';
  import Icons, { type IconName } from './Icons.svelte';

  export interface GlideTabItem {
    id: string;
    label: string;
    icon?: IconName;
  }

  interface Props {
    items: GlideTabItem[];
    value: string;
    onchange: (id: string) => void;
    orientation?: 'vertical' | 'horizontal';
    ariaLabel: string;
    compact?: boolean;
    roleMode?: 'tablist' | 'radiogroup';
  }

  let {
    items,
    value,
    onchange,
    orientation = 'horizontal',
    ariaLabel,
    compact = false,
    roleMode = 'tablist'
  }: Props = $props();

  let containerEl: HTMLDivElement | undefined = $state();
  let pillStyle = $state('opacity: 0;');
  let pillReady = $state(false);
  let hoverStyle = $state('opacity: 0;');
  let hoverIdx = $state<number | null>(null);

  function measurePill(): void {
    if (!containerEl) return;
    const activeBtn = containerEl.querySelector<HTMLButtonElement>('[data-active="true"]');
    if (!activeBtn) {
      pillStyle = 'opacity: 0;';
      return;
    }
    const left = activeBtn.offsetLeft;
    const top = activeBtn.offsetTop;
    const width = activeBtn.offsetWidth;
    const height = activeBtn.offsetHeight;
    pillStyle = `transform: translate3d(${left}px, ${top}px, 0); width: ${width}px; height: ${height}px; opacity: 1;`;
    if (!pillReady) {
      requestAnimationFrame(() => {
        pillReady = true;
      });
    }
  }

  function handleHover(evt: MouseEvent, idx: number, itemId: string): void {
    if (orientation !== 'vertical') return;
    if (itemId === value) {
      hoverIdx = null;
      hoverStyle = 'opacity: 0;';
      return;
    }
    const btn = evt.currentTarget as HTMLButtonElement;
    hoverIdx = idx;
    hoverStyle = `transform: translate3d(${btn.offsetLeft}px, ${btn.offsetTop}px, 0); width: ${btn.offsetWidth}px; height: ${btn.offsetHeight}px; opacity: 1;`;
  }

  function clearHover(): void {
    hoverIdx = null;
    hoverStyle = 'opacity: 0;';
  }

  $effect(() => {
    void value;
    void items.length;
    void tick().then(measurePill);
  });

  $effect(() => {
    if (!containerEl || typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(() => measurePill());
    observer.observe(containerEl);
    return () => observer.disconnect();
  });

  function handleKeydown(evt: KeyboardEvent, idx: number): void {
    const forward = orientation === 'vertical' ? 'ArrowDown' : 'ArrowRight';
    const backward = orientation === 'vertical' ? 'ArrowUp' : 'ArrowLeft';
    if (evt.key !== forward && evt.key !== backward) return;
    evt.preventDefault();
    const delta = evt.key === forward ? 1 : -1;
    const nextIdx = (idx + delta + items.length) % items.length;
    const nextItem = items[nextIdx];
    onchange(nextItem.id);
    void tick().then(() => {
      const target = containerEl?.querySelectorAll<HTMLButtonElement>('button')[nextIdx];
      target?.focus();
    });
  }
</script>

<div
  bind:this={containerEl}
  role={roleMode}
  aria-label={ariaLabel}
  aria-orientation={orientation}
  class={[
    'glide-tabs',
    orientation === 'vertical' ? 'is-vertical' : 'is-horizontal',
    compact && 'is-compact'
  ]}
  onmouseleave={clearHover}
>
  {#if orientation === 'vertical'}
    <span
      class={['glide-hover-pill', hoverIdx !== null && 'is-visible']}
      style={hoverStyle}
      aria-hidden="true"
    ></span>
  {/if}

  <span
    class={['glide-pill', pillReady && 'is-animated']}
    style={pillStyle}
    aria-hidden="true"
  ></span>

  {#each items as item, idx (item.id)}
    <button
      type="button"
      role={roleMode === 'tablist' ? 'tab' : 'radio'}
      aria-selected={roleMode === 'tablist' ? item.id === value : undefined}
      aria-checked={roleMode === 'radiogroup' ? item.id === value : undefined}
      tabindex={item.id === value ? 0 : -1}
      data-active={item.id === value ? 'true' : 'false'}
      class={['glide-tab-btn', item.id === value && 'is-active']}
      onclick={() => onchange(item.id)}
      onmouseenter={(e) => handleHover(e, idx, item.id)}
      onkeydown={(e) => handleKeydown(e, idx)}
    >
      {#if item.icon}
        <span class="glide-icon">
          <Icons name={item.icon} size={compact ? 13 : 15} />
        </span>
      {/if}
      <span>{item.label}</span>
    </button>
  {/each}
</div>

<style>
  .glide-tabs {
    position: relative;
    display: inline-flex;
  }

  .glide-tabs.is-horizontal {
    flex-direction: row;
    align-items: center;
    gap: 2px;
    padding: 3px;
    border-radius: 9999px;
    background: var(--bg-subtle);
    border: 1px solid var(--border);
  }

  .glide-tabs.is-vertical {
    flex-direction: column;
    align-items: stretch;
    gap: 2px;
    width: 100%;
  }

  .glide-pill {
    position: absolute;
    top: 0;
    left: 0;
    pointer-events: none;
    z-index: 1;
    border-radius: 9999px;
    background: var(--pill-active-bg);
    box-shadow: var(--pill-active-shadow);
  }

  /* Smooth pointer-tracking hover ghost pill for sidebar nav */
  .glide-hover-pill {
    position: absolute;
    top: 0;
    left: 0;
    pointer-events: none;
    z-index: 0;
    border-radius: 9px;
    background: rgba(42, 40, 37, 0.045);
    opacity: 0;
    transition:
      transform 210ms var(--ease-spring),
      width 190ms var(--ease-spring),
      height 190ms var(--ease-spring),
      opacity 150ms ease;
  }

  :global(html[data-theme="dark"]) .glide-hover-pill {
    background: rgba(242, 239, 233, 0.055);
  }

  /* Calm warm-stone active nav pill (never bright teal) */
  .glide-tabs.is-vertical .glide-pill {
    border-radius: 9px;
    background: var(--nav-active-bg);
    box-shadow: none;
  }

  .glide-pill.is-animated {
    transition:
      transform 260ms var(--ease-spring),
      width 240ms var(--ease-spring),
      height 240ms var(--ease-spring),
      opacity 160ms ease;
  }

  .glide-tab-btn {
    position: relative;
    z-index: 2;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    height: 28px;
    padding: 0 11px;
    border: 0;
    border-radius: 9999px;
    background: transparent;
    color: var(--ink-muted);
    font-size: 12.5px;
    font-weight: 500;
    white-space: nowrap;
    cursor: pointer;
    transition: color 160ms var(--ease-snap), transform 120ms ease;
  }

  .glide-icon {
    display: inline-flex;
    transition: transform 180ms var(--ease-spring);
  }

  .glide-tabs.is-vertical .glide-tab-btn:hover .glide-icon {
    transform: translateX(1.5px) scale(1.06);
  }

  .glide-tabs.is-vertical .glide-tab-btn:active {
    transform: scale(0.985);
  }

  .glide-tabs.is-compact .glide-tab-btn {
    height: 25px;
    padding: 0 8px;
    font-size: 11.5px;
  }

  .glide-tabs.is-vertical .glide-tab-btn {
    justify-content: flex-start;
    height: 35px;
    padding: 0 11px;
    border-radius: 9px;
    gap: 9px;
    font-size: 13px;
    color: var(--ink-body);
  }

  .glide-tab-btn:hover {
    color: var(--ink);
  }

  .glide-tab-btn.is-active {
    color: var(--ink);
  }

  .glide-tabs.is-vertical .glide-tab-btn.is-active {
    color: var(--nav-active-ink);
  }
</style>
