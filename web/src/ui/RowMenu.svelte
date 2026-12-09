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
  let menuStyle = $state('');
  let wrapEl = $state(null);
  let menuEl = $state(null);

  function portal(node) {
    document.body.appendChild(node);
    return {
      destroy() {
        node.remove();
      },
    };
  }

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
      const mobile = window.innerWidth <= 820;
      const bottomSafe = mobile ? 76 : 16;
      const itemHeight = mobile ? 42 : 36;
      const estimatedHeight = Math.min(340, items.length * itemHeight + 14);
      const spaceBelow = window.innerHeight - rect.bottom - bottomSafe;
      const spaceAbove = rect.top - 16;
      const openUp = spaceBelow < estimatedHeight && spaceAbove > spaceBelow;
      const right = Math.max(8, Math.round(window.innerWidth - rect.right));
      if (openUp) {
        const bottom = Math.max(bottomSafe, Math.round(window.innerHeight - rect.top + 4));
        menuStyle = `position:fixed;right:${right}px;bottom:${bottom}px;top:auto;z-index:200;`;
      } else {
        const top = Math.max(8, Math.round(rect.bottom + 4));
        menuStyle = `position:fixed;right:${right}px;top:${top}px;bottom:auto;z-index:200;`;
      }
    } else {
      menuStyle = '';
    }
    open = true;
    closeActiveMenu = closeSelf;
  }

  function handleWindowClick(event) {
    if (
      open &&
      wrapEl &&
      !wrapEl.contains(event.target) &&
      (!menuEl || !menuEl.contains(event.target))
    ) {
      closeSelf();
    }
  }

  function handleKeydown(event) {
    if (open && event.key === 'Escape') {
      closeSelf();
    }
  }

  function handleScroll(event) {
    if (open && (!menuEl || !menuEl.contains(event.target))) {
      closeSelf();
    }
  }

  $effect(() => {
    if (!open) return;
    window.addEventListener('scroll', handleScroll, true);
    window.addEventListener('resize', closeSelf);
    return () => {
      window.removeEventListener('scroll', handleScroll, true);
      window.removeEventListener('resize', closeSelf);
    };
  });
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
    <div
      class="row-menu"
      style={menuStyle}
      role="menu"
      aria-label={label}
      bind:this={menuEl}
      use:portal
    >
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
