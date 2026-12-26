<script lang="ts">
  import type { Snippet } from 'svelte';

  interface Props {
    open: boolean;
    onclose: () => void;
    align?: 'left' | 'right';
    placement?: 'bottom' | 'top';
    width?: string;
    trigger: Snippet;
    children: Snippet;
  }

  let {
    open,
    onclose,
    align = 'right',
    placement = 'bottom',
    width = '280px',
    trigger,
    children
  }: Props = $props();

  let wrapEl: HTMLDivElement | undefined = $state();

  $effect(() => {
    if (!open) return;
    function onDocPointerDown(evt: MouseEvent): void {
      if (wrapEl && !wrapEl.contains(evt.target as Node)) {
        onclose();
      }
    }
    function onDocKeydown(evt: KeyboardEvent): void {
      if (evt.key === 'Escape') {
        evt.stopPropagation();
        onclose();
      }
    }
    document.addEventListener('mousedown', onDocPointerDown, true);
    document.addEventListener('keydown', onDocKeydown, true);
    return () => {
      document.removeEventListener('mousedown', onDocPointerDown, true);
      document.removeEventListener('keydown', onDocKeydown, true);
    };
  });
</script>

<div class="origin-wrap" bind:this={wrapEl}>
  {@render trigger()}

  {#if open}
    <div
      class="origin-menu"
      class:align-left={align === 'left'}
      class:align-right={align === 'right'}
      class:place-top={placement === 'top'}
      class:place-bottom={placement === 'bottom'}
      style="width: {width};"
    >
      {@render children()}
    </div>
  {/if}
</div>

<style>
  .origin-wrap {
    position: relative;
    display: inline-flex;
  }

  .origin-menu {
    position: absolute;
    z-index: 40;
    padding: 12px;
    border-radius: 12px;
    background: var(--bg-surface);
    border: 1px solid var(--border);
    box-shadow: var(--shadow-popover);
    animation: origin-grow 190ms var(--ease-spring) forwards;
  }

  .origin-menu.place-bottom {
    top: calc(100% + 6px);
  }
  .origin-menu.place-top {
    bottom: calc(100% + 6px);
  }
  .origin-menu.align-right {
    right: 0;
  }
  .origin-menu.align-left {
    left: 0;
  }

  .origin-menu.place-bottom.align-right {
    transform-origin: top right;
  }
  .origin-menu.place-bottom.align-left {
    transform-origin: top left;
  }
  .origin-menu.place-top.align-right {
    transform-origin: bottom right;
  }
  .origin-menu.place-top.align-left {
    transform-origin: bottom left;
  }

  @keyframes origin-grow {
    from {
      opacity: 0;
      transform: scale(0.92) translateY(-4px);
    }
    to {
      opacity: 1;
      transform: scale(1) translateY(0);
    }
  }
</style>
