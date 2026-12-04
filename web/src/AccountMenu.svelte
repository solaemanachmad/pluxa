<script>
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
    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor"
         stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <circle cx="12" cy="8" r="3.5" /><path d="M4.5 21v-2a5 5 0 0 1 5-5h5a5 5 0 0 1 5 5v2" />
    </svg>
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
      <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor"
           stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4m7 4 5 5-5 5m5-5H9" />
      </svg>
      Sign out
    </button>
  </div>
</details>
