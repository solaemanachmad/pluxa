<script>
  import { LogOut, User } from '@lucide/svelte';

  let { user, onAccount, onHome, onSignOut } = $props();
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

<details class="account-disclosure" bind:this={disclosure}>
  <summary class="toolbar-control" bind:this={trigger} aria-label="Account menu" title="Account menu">
    <User size={18} strokeWidth={1.8} aria-hidden="true" />
  </summary>
  <div class="account-panel">
    {#if user?.email}
      <div class="account-identity">
        <strong>{user.username || 'Account'}</strong>
        <span>{user.email}</span>
      </div>
    {/if}
    {#if onAccount}<button type="button" onclick={() => select(onAccount)}>Account settings</button>{/if}
    {#if onHome}<button type="button" onclick={() => select(onHome)}>Home</button>{/if}
    <button type="button" class="account-sign-out" onclick={() => select(onSignOut)}>
      <LogOut size={16} strokeWidth={1.8} aria-hidden="true" />
      Sign out
    </button>
  </div>
</details>
