<script module>
  let closeActiveMenu = null;
</script>

<script>
  import { onDestroy } from 'svelte';
  import { Ellipsis } from '@lucide/svelte';

  let {
    label = 'Actions',
    items = [],
    iconSize = 16,
    className = '',
  } = $props();

  let open = $state(false);
  let openUp = $state(false);
  let wrapEl = $state(null);

  function closeSelf() {
    open = false;
    if (closeActiveMenu === closeSelf) {
      closeActiveMenu = null;
    }
  }

  onDestroy(closeSelf);

  function toggle(event) {
    event.stopPropagation();
    if (open) {
      closeSelf();
      return;
    }
    if (closeActiveMenu && closeActiveMenu !== closeSelf) {
      closeActiveMenu();
    }
    const rect = event.currentTarget?.getBoundingClientRect?.();
    if (rect) {
      const clearance = window.innerWidth <= 820 ? 280 : 210;
      openUp = window.innerHeight - rect.bottom < clearance && rect.top > 160;
    } else {
      openUp = false;
    }
    open = true;
    closeActiveMenu = closeSelf;
  }

  function handleWindowClick(event) {
    if (open && wrapEl && !wrapEl.contains(event.target)) {
      closeSelf();
    }
  }

  function handleKeydown(event) {
    if (open && event.key === 'Escape') {
      closeSelf();
    }
  }
</script>

<svelte:window onclick={handleWindowClick} onkeydown={handleKeydown} />

<div class={`row-menu-wrap ${className}`.trim()} bind:this={wrapEl}>
  <button
    type="button"
    class="icon-btn"
    aria-haspopup="menu"
    aria-expanded={open}
    aria-label={label}
    title={label}
    onclick={toggle}
  >
    <Ellipsis size={iconSize} aria-hidden="true" />
  </button>

  {#if open}
    <div class="row-menu" class:row-menu-up={openUp} role="menu" aria-label={label}>
      {#each items as item (item.label)}
        <button
          type="button"
          role="menuitem"
          class:danger={item.danger}
          disabled={item.disabled}
          onclick={(e) => {
            e.stopPropagation();
            closeSelf();
            item.onclick?.(e);
          }}
        >
          {item.label}
        </button>
      {/each}
    </div>
  {/if}
</div>
