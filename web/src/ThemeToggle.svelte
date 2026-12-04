<script>
  let { theme, onclick } = $props();
  const label = $derived(theme === 'dark' ? 'Switch to light mode' : 'Switch to dark mode');
</script>

<button type="button" class="toolbar-control" {onclick} aria-label={label} title={label}>
  <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor"
       stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    {#if theme === 'dark'}
      <circle cx="12" cy="12" r="4" />
      <path d="M12 2v2m0 16v2M4.93 4.93l1.41 1.41m11.32 11.32 1.41 1.41M2 12h2m16 0h2M4.93 19.07l1.41-1.41M17.66 6.34l1.41-1.41" />
    {:else}
      <path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79Z" />
    {/if}
  </svg>
</button>
