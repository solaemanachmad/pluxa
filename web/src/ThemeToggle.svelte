<script>
  import { Moon, Sun } from '@lucide/svelte';

  let { theme, onclick } = $props();
  const label = $derived(theme === 'dark' ? 'Switch to light mode' : 'Switch to dark mode');
</script>

<button type="button" class="toolbar-control" {onclick} aria-label={label} title={label}>
  {#if theme === 'dark'}
    <Sun size={18} strokeWidth={1.8} aria-hidden="true" />
  {:else}
    <Moon size={18} strokeWidth={1.8} aria-hidden="true" />
  {/if}
</button>
