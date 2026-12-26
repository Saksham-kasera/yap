<script lang="ts">
  interface Props {
    rows?: number;
    compact?: boolean;
  }

  let { rows = 3, compact = false }: Props = $props();
</script>

<div class="skeleton-wrap" class:is-compact={compact} aria-busy="true" aria-label="Loading">
  {#each Array.from({ length: rows }) as _, i (i)}
    <div class="skeleton-row">
      <div class="skeleton-bar skeleton-title" style="width: {i % 2 === 0 ? 58 : 42}%;"></div>
      {#if !compact}
        <div class="skeleton-bar skeleton-line" style="width: {i % 2 === 0 ? 84 : 71}%;"></div>
      {/if}
    </div>
  {/each}
</div>

<style>
  .skeleton-wrap {
    display: flex;
    flex-direction: column;
    border-top: 1px solid var(--border);
  }

  .skeleton-wrap.is-compact {
    border-top: 0;
  }

  .skeleton-row {
    display: flex;
    flex-direction: column;
    gap: 7px;
    padding: 13px 0;
    border-bottom: 1px solid var(--border);
  }

  .skeleton-wrap.is-compact .skeleton-row {
    padding: 6px 0;
    border-bottom: 0;
  }

  .skeleton-bar {
    border-radius: 5px;
    background: linear-gradient(
      90deg,
      var(--shimmer-a) 0%,
      var(--shimmer-b) 50%,
      var(--shimmer-a) 100%
    );
    background-size: 200% 100%;
    animation: warm-shimmer 1.3s ease-in-out infinite;
  }

  .skeleton-title {
    height: 11px;
  }

  .skeleton-line {
    height: 9px;
  }

  @keyframes warm-shimmer {
    0% {
      background-position: 100% 0;
    }
    100% {
      background-position: -100% 0;
    }
  }
</style>
