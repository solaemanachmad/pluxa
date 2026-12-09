<script>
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

  function toggle(event) {
    event.stopPropagation();
    if (open) {
      open = false;
      return;
    }
    const rect = event.currentTarget?.getBoundingClientRect?.();
    if (rect) {
      const clearance = window.innerWidth <= 820 ? 280 : 210;
      openUp = window.innerHeight - rect.bottom < clearance && rect.top > 160;
    } else {
      openUp = false;
    }
    open = true;
  }

  function handleWindowClick(event) {
    if (open && wrapEl && !wrapEl.contains(event.target)) {
      open = false;
    }
  }

  function handleKeydown(event) {
    if (open && event.key === 'Escape') {
      open = false;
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
            open = false;
            item.onclick?.(e);
          }}
        >
          {item.label}
        </button>
      {/each}
    </div>
  {/if}
</div>
