<script lang="ts">
  export type IconName =
    | 'yap'
    | 'mic'
    | 'insights'
    | 'dictionary'
    | 'snippets'
    | 'vibe'
    | 'words'
    | 'history'
    | 'privacy'
    | 'sun'
    | 'moon'
    | 'monitor'
    | 'chevron-down'
    | 'check'
    | 'x'
    | 'plus'
    | 'trash'
    | 'search'
    | 'undo'
    | 'paste'
    | 'lock'
    | 'sparkles'
    | 'keyboard'
    | 'upload'
    | 'sort'
    | 'edit'
    | 'code'
    | 'globe'
    | 'message'
    | 'mail'
    | 'doc'
    | 'apps'
    | 'list-bullet'
    | 'list-num'
    | 'link'
    | 'home'
    | 'style'
    | 'settings'
    | 'help';

  interface Props {
    name: IconName;
    size?: number;
    class?: string;
    animated?: boolean;
  }

  let { name, size = 16, class: className = '', animated = false }: Props = $props();
</script>

{#if name === 'yap'}
  <svg
    width={size}
    height={size}
    viewBox="0 0 28 28"
    fill="none"
    class={className}
    aria-hidden="true"
  >
    <rect x="2" y="2" width="24" height="24" rx="7.5" fill="var(--accent)" />
    <rect x="7.6" y="11" width="2.7" height="6" rx="1.35" fill="var(--accent-ink)" />
    <rect x="12.65" y="7.5" width="2.7" height="13" rx="1.35" fill="var(--accent-ink)" />
    <rect x="17.7" y="10" width="2.7" height="8" rx="1.35" fill="var(--accent-ink)" />
  </svg>
{:else}
  <svg
    width={size}
    height={size}
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    stroke-width="1.5"
    stroke-linecap="round"
    stroke-linejoin="round"
    class={className}
    aria-hidden="true"
  >
    {#if name === 'mic'}
      <rect x="9" y="3" width="6" height="11" rx="3" />
      <path d="M5 11a7 7 0 0 0 14 0" />
      <path d="M12 18v3" />
      <path d="M8.5 21h7" />
    {:else if name === 'insights'}
      <path d="M4 19h16" />
      <path d="M7 15v-3" />
      <path d="M12 15V7" />
      <path d="M17 15v-5" />
    {:else if name === 'dictionary' || name === 'words'}
      <path d="M4 19.5A2.5 2.5 0 0 1 6.5 17H20" />
      <path d="M6.5 2H20v20H6.5A2.5 2.5 0 0 1 4 19.5v-15A2.5 2.5 0 0 1 6.5 2z" />
      <path d="M9 8h6M9 12h4" />
    {:else if name === 'snippets'}
      <path d="M7 7h10" />
      <path d="M7 12h6" />
      <path d="M7 17h4" />
      <path d="M16 14l2.5 2.5L16 19" />
      <path d="M13.5 16.5h5" />
    {:else if name === 'vibe'}
      <path d="M4 7h16" />
      <path d="M4 12h10" />
      <path d="M4 17h13" />
      <circle cx="18" cy="12" r="2" />
    {:else if name === 'history'}
      <circle cx="12" cy="12" r="9" />
      <path d="M12 7v5l3.2 1.9" />
    {:else if name === 'privacy'}
      <path d="M12 3l7.5 3v5.5c0 4.5-3.2 8.2-7.5 9.5-4.3-1.3-7.5-5-7.5-9.5V6L12 3z" />
      <path d="M9 12l2 2 4-4" />
    {:else if name === 'sun'}
      <circle cx="12" cy="12" r="4" />
      <path d="M12 2.5v2M12 19.5v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2.5 12h2M19.5 12h2M6.3 17.7l-1.4 1.4M19.1 4.9l-1.4 1.4" />
    {:else if name === 'moon'}
      <path d="M20.5 13.1A8.5 8.5 0 1 1 10.9 3.5a6.6 6.6 0 0 0 9.6 9.6z" />
    {:else if name === 'monitor'}
      <rect x="3" y="4" width="18" height="12.5" rx="2" />
      <path d="M8.5 20.5h7M12 16.5v4" />
    {:else if name === 'chevron-down'}
      <path d="M6 9l6 6 6-6" />
    {:else if name === 'check'}
      <path
        d="M5 12.5l4.5 4.5L19 7.5"
        class={animated ? 'draw-check' : ''}
      />
    {:else if name === 'x'}
      <path d="M6 6l12 12M18 6L6 18" />
    {:else if name === 'plus'}
      <path d="M12 5v14M5 12h14" />
    {:else if name === 'trash'}
      <path d="M4 7h16" />
      <path d="M9 7V5a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2" />
      <path d="M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12" />
    {:else if name === 'search'}
      <circle cx="11" cy="11" r="7" />
      <path d="M20 20l-3.6-3.6" />
    {:else if name === 'undo'}
      <path d="M9 14L4 9l5-5" />
      <path d="M20 20v-7a4 4 0 0 0-4-4H4" />
    {:else if name === 'paste'}
      <rect x="8" y="3" width="8" height="4" rx="1" />
      <path d="M16 5h2a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2h2" />
    {:else if name === 'lock'}
      <rect x="5" y="11" width="14" height="9" rx="2" />
      <path d="M8 11V8a4 4 0 0 1 8 0v3" />
    {:else if name === 'sparkles'}
      <path d="M12 3l1.9 5.3L19 10.2l-5.1 1.9L12 17.4l-1.9-5.3L5 10.2l5.1-1.9z" />
    {:else if name === 'keyboard'}
      <rect x="3" y="6" width="18" height="12" rx="2" />
      <path d="M7 10h.01M11 10h.01M15 10h.01M17 10h.01M7 14h10" />
    {:else if name === 'upload'}
      <path d="M12 16V4" />
      <path d="M7.5 8.5L12 4l4.5 4.5" />
      <path d="M4 17v1.5A1.5 1.5 0 0 0 5.5 20h13a1.5 1.5 0 0 0 1.5-1.5V17" />
    {:else if name === 'sort'}
      <path d="M4 7h11" />
      <path d="M4 12h8" />
      <path d="M4 17h5" />
      <path d="M17 8v10" />
      <path d="M14.5 15.5L17 18l2.5-2.5" />
    {:else if name === 'edit'}
      <path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L8 18l-4 1 1-4 11.5-11.5z" />
    {:else if name === 'code'}
      <path d="M8 8l-4 4 4 4" />
      <path d="M16 8l4 4-4 4" />
      <path d="M13.5 5.5l-3 13" />
    {:else if name === 'globe'}
      <circle cx="12" cy="12" r="9" />
      <path d="M3.5 12h17" />
      <path d="M12 3a13.5 13.5 0 0 1 0 18" />
      <path d="M12 3a13.5 13.5 0 0 0 0 18" />
    {:else if name === 'message'}
      <path d="M20 12a7.5 7.5 0 0 1-11.2 6.5L4 20l1.4-4.2A7.5 7.5 0 1 1 20 12z" />
    {:else if name === 'mail'}
      <rect x="3" y="5" width="18" height="14" rx="2" />
      <path d="M4 7l8 6 8-6" />
    {:else if name === 'doc'}
      <path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z" />
      <path d="M14 3v5h5" />
      <path d="M9 13h6M9 17h4" />
    {:else if name === 'apps'}
      <rect x="4" y="4" width="6.5" height="6.5" rx="1.5" />
      <rect x="13.5" y="4" width="6.5" height="6.5" rx="1.5" />
      <rect x="4" y="13.5" width="6.5" height="6.5" rx="1.5" />
      <rect x="13.5" y="13.5" width="6.5" height="6.5" rx="1.5" />
    {:else if name === 'list-bullet'}
      <circle cx="5" cy="7" r="1" fill="currentColor" stroke="none" />
      <circle cx="5" cy="12" r="1" fill="currentColor" stroke="none" />
      <circle cx="5" cy="17" r="1" fill="currentColor" stroke="none" />
      <path d="M9 7h11M9 12h11M9 17h11" />
    {:else if name === 'list-num'}
      <path d="M4.5 6.5h1.5V9.5M4.5 9.5h3" />
      <path d="M4.5 14.5h2.5l-2.5 3h2.8" />
      <path d="M10 7.5h10M10 12h10M10 16.5h10" />
    {:else if name === 'link'}
      <path d="M10 13a4.5 4.5 0 0 0 6.4 0l2-2a4.5 4.5 0 0 0-6.4-6.4l-1.2 1.2" />
      <path d="M14 11a4.5 4.5 0 0 0-6.4 0l-2 2a4.5 4.5 0 0 0 6.4 6.4l1.2-1.2" />
    {:else if name === 'home'}
      <rect x="4" y="4" width="6.5" height="6.5" rx="1.5" />
      <rect x="13.5" y="4" width="6.5" height="6.5" rx="1.5" />
      <rect x="4" y="13.5" width="6.5" height="6.5" rx="1.5" />
      <rect x="13.5" y="13.5" width="6.5" height="6.5" rx="1.5" />
    {:else if name === 'style'}
      <path d="M4 6h10M9 6v12" />
      <path d="M14 11h6M17 11v7" />
    {:else if name === 'settings'}
      <circle cx="12" cy="12" r="3" />
      <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.604.852.997 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" />
    {:else if name === 'help'}
      <circle cx="12" cy="12" r="9" />
      <path d="M9.6 9.3a2.5 2.5 0 1 1 3.7 2.2c-.8.45-1.3.95-1.3 1.9" />
      <circle cx="12" cy="16.8" r="0.6" fill="currentColor" stroke="none" />
    {/if}
  </svg>
{/if}

<style>
  .draw-check {
    stroke-dasharray: 24;
    stroke-dashoffset: 24;
    animation: check-draw 260ms cubic-bezier(0.22, 1, 0.36, 1) forwards;
  }

  @keyframes check-draw {
    to {
      stroke-dashoffset: 0;
    }
  }
</style>
