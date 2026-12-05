<script>
  import { Activity, House, LogOut, Moon, Plug, Settings, Sun, User } from '@lucide/svelte';

  let { user, theme, dock = false, active = false, onTheme, onActivity, onModules, onAccount, onHome, onSignOut } = $props();
  let disclosure = $state();
  let trigger = $state();

  function closeOutside(event) {
    if (disclosure?.open && event.target instanceof Node && !disclosure.contains(event.target)) {
      disclosure.open = false;
    }
  }

  function closeOnEscape(event) {
    if (event.key === 'Escape' && disclosure?.open) {
      event.preventDefault();
      disclosure.open = false;
      trigger?.focus();
    }
  }

  function select(action) {
    disclosure.open = false;
    action();
  }
</script>

<svelte:window onclick={closeOutside} onkeydown={closeOnEscape} />

<details class="account-disclosure" class:dock-account={dock} bind:this={disclosure}>
  <summary class="toolbar-control" class:active bind:this={trigger} aria-label="Account menu" title="Account menu">
    <User size={18} strokeWidth={1.8} aria-hidden="true" />
    {#if dock}<span>Account</span>{/if}
  </summary>
  <div class="account-panel">
    {#if user?.email}
      <div class="account-identity">
        <strong>{user.username || 'Account'}</strong>
        <span>{user.email}</span>
      </div>
    {/if}
    {#if onAccount}<button type="button" onclick={() => select(onAccount)}><Settings size={16} aria-hidden="true" /> Account settings</button>{/if}
    {#if onTheme}
      <button type="button" onclick={() => select(onTheme)}>
        {#if theme === 'dark'}<Sun size={16} aria-hidden="true" /> Light appearance
        {:else}<Moon size={16} aria-hidden="true" /> Dark appearance{/if}
      </button>
    {/if}
    {#if onActivity}<button type="button" onclick={() => select(onActivity)}><Activity size={16} aria-hidden="true" /> Activity</button>{/if}
    {#if onModules}<button type="button" onclick={() => select(onModules)}><Plug size={16} aria-hidden="true" /> Integrations</button>{/if}
    {#if onHome}<button type="button" onclick={() => select(onHome)}><House size={16} aria-hidden="true" /> Home</button>{/if}
    <button type="button" class="account-sign-out" onclick={() => select(onSignOut)}>
      <LogOut size={16} strokeWidth={1.8} aria-hidden="true" />
      Sign out
    </button>
  </div>
</details>
