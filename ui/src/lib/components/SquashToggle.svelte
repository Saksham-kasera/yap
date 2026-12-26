<script lang="ts">
  interface Props {
    checked: boolean;
    onchange: (next: boolean) => void;
    label: string;
    disabled?: boolean;
    compact?: boolean;
  }

  let { checked, onchange, label, disabled = false, compact = false }: Props = $props();

  let squashing = $state(false);
  let squashTimer: number | null = null;

  function toggle(): void {
    if (disabled) return;
    squashing = true;
    if (squashTimer !== null) window.clearTimeout(squashTimer);
    squashTimer = window.setTimeout(() => {
      squashing = false;
    }, 200);
    onchange(!checked);
  }
</script>

<button
  type="button"
  role="switch"
  aria-checked={checked}
  aria-label={label}
  {disabled}
  class="squash-toggle"
  class:is-on={checked}
  class:is-compact={compact}
  class:is-squashing={squashing}
  onclick={toggle}
>
  <span class="squash-thumb" aria-hidden="true"></span>
</button>

<style>
  .squash-toggle {
    position: relative;
    display: inline-flex;
    align-items: center;
    width: 38px;
    height: 22px;
    padding: 0;
    border: 0;
    border-radius: 9999px;
    background: var(--switch-off);
    cursor: pointer;
    flex-shrink: 0;
    transition: background-color 180ms var(--ease-snap);
  }

  .squash-toggle.is-compact {
    width: 32px;
    height: 18px;
  }

  .squash-toggle.is-on {
    background: var(--accent);
  }

  .squash-toggle:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }

  .squash-thumb {
    position: absolute;
    left: 2px;
    width: 18px;
    height: 18px;
    border-radius: 9999px;
    background: var(--switch-thumb);
    box-shadow: 0 1px 2.5px rgba(0, 0, 0, 0.22);
    transform-origin: center;
    transition:
      transform 220ms var(--ease-squash),
      width 160ms var(--ease-snap),
      left 220ms var(--ease-squash),
      background-color 180ms ease;
  }

  .squash-toggle.is-compact .squash-thumb {
    width: 14px;
    height: 14px;
  }

  .squash-toggle.is-on .squash-thumb {
    left: 18px;
    background: var(--accent-ink);
  }

  .squash-toggle.is-compact.is-on .squash-thumb {
    left: 16px;
  }

  /* Horizontal squash-and-stretch during state toggle */
  .squash-toggle.is-squashing .squash-thumb,
  .squash-toggle:active:not(:disabled) .squash-thumb {
    width: 23px;
  }

  .squash-toggle.is-squashing.is-on .squash-thumb,
  .squash-toggle.is-on:active:not(:disabled) .squash-thumb {
    left: 13px;
  }

  .squash-toggle.is-compact.is-squashing .squash-thumb,
  .squash-toggle.is-compact:active:not(:disabled) .squash-thumb {
    width: 18px;
  }

  .squash-toggle.is-compact.is-squashing.is-on .squash-thumb,
  .squash-toggle.is-compact.is-on:active:not(:disabled) .squash-thumb {
    left: 12px;
  }
</style>
