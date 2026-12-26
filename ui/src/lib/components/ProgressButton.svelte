<script lang="ts">
  import Icons from './Icons.svelte';

  export type ButtonStatus = 'idle' | 'loading' | 'success' | 'error';

  interface Props {
    status: ButtonStatus;
    idleLabel: string;
    loadingLabel?: string;
    successLabel?: string;
    errorLabel?: string;
    variant?: 'primary' | 'secondary';
    disabled?: boolean;
    onclick?: () => void;
    type?: 'button' | 'submit';
  }

  let {
    status = 'idle',
    idleLabel,
    loadingLabel = 'Working…',
    successLabel = 'Done',
    errorLabel = 'Failed',
    variant = 'primary',
    disabled = false,
    onclick,
    type = 'button'
  }: Props = $props();
</script>

<button
  {type}
  {onclick}
  disabled={disabled || status === 'loading'}
  class="yap-btn progress-btn"
  class:yap-btn-primary={variant === 'primary' && status !== 'error'}
  class:yap-btn-secondary={variant === 'secondary' && status !== 'error'}
  class:is-success={status === 'success'}
  class:is-error={status === 'error'}
  aria-busy={status === 'loading'}
>
  <span class="progress-inner">
    {#if status === 'loading'}
      <span class="spinner" aria-hidden="true"></span>
      <span>{loadingLabel}</span>
    {:else if status === 'success'}
      <Icons name="check" size={14} animated={true} />
      <span>{successLabel}</span>
    {:else if status === 'error'}
      <Icons name="x" size={14} />
      <span>{errorLabel}</span>
    {:else}
      <span>{idleLabel}</span>
    {/if}
  </span>
</button>

<style>
  .progress-btn {
    min-width: 96px;
    transition:
      background-color 180ms var(--ease-snap),
      color 180ms var(--ease-snap),
      border-color 180ms var(--ease-snap),
      transform 140ms ease;
  }

  .progress-inner {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
  }

  .progress-btn.is-success {
    background: var(--success);
    border-color: var(--success);
    color: #FFFFFF;
  }

  .progress-btn.is-error {
    background: var(--error);
    border-color: var(--error);
    color: #FFFFFF;
  }

  .spinner {
    width: 13px;
    height: 13px;
    border-radius: 50%;
    border: 1.75px solid currentColor;
    border-right-color: transparent;
    animation: yap-spin 0.7s linear infinite;
  }

  @keyframes yap-spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
