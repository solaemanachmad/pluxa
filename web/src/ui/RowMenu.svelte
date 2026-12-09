<script module>
  let closeActiveMenu = null;
</script>

<script>
  import { onDestroy } from 'svelte';
  import { Ellipsis, X } from '@lucide/svelte';

  let {
    label = 'Actions',
    items = [],
    iconSize = 16,
    className = '',
  } = $props();

  let open = $state(false);
  let isMobileSheet = $state(false);
  let menuStyle = $state('');
  let wrapEl = $state(null);
  let menuEl = $state(null);

  const sheetTitle = $derived(
    label.replace(/^Actions for\s+/i, '').trim() || 'Actions'
  );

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
    isMobileSheet = false;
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

    const mobile = window.innerWidth <= 720;
    if (mobile) {
      isMobileSheet = true;
      menuStyle = '';
      open = true;
      closeActiveMenu = closeSelf;
      return;
    }

    isMobileSheet = false;
    const rect = event.currentTarget?.getBoundingClientRect?.();
    if (rect) {
      const margin = 12;
      const estimatedHeight = Math.min(340, items.length * 36 + 14);
      const canPlaceLeft = rect.left >= 188;
      const right = canPlaceLeft
        ? Math.max(margin, Math.round(window.innerWidth - rect.left + 8))
        : Math.max(margin, Math.round(window.innerWidth - rect.right));
      const spaceBelow = window.innerHeight - rect.top - margin;
      const spaceAbove = rect.bottom - margin;

      if (canPlaceLeft) {
        if (spaceBelow >= estimatedHeight || spaceBelow >= spaceAbove) {
          const top = Math.max(
            margin,
            Math.min(Math.round(rect.top), window.innerHeight - estimatedHeight - margin)
          );
          menuStyle = `position:fixed;right:${right}px;top:${top}px;bottom:auto;z-index:200;`;
        } else {
          const bottom = Math.max(
            margin,
            Math.round(window.innerHeight - rect.bottom)
          );
          menuStyle = `position:fixed;right:${right}px;bottom:${bottom}px;top:auto;z-index:200;`;
        }
      } else {
        const openUp =
          window.innerHeight - rect.bottom - margin < estimatedHeight &&
          rect.top > window.innerHeight - rect.bottom;
        if (openUp) {
          const bottom = Math.max(margin, Math.round(window.innerHeight - rect.top + 4));
          menuStyle = `position:fixed;right:${right}px;bottom:${bottom}px;top:auto;z-index:200;`;
        } else {
          const top = Math.max(margin, Math.round(rect.bottom + 4));
          menuStyle = `position:fixed;right:${right}px;top:${top}px;bottom:auto;z-index:200;`;
        }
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
      !isMobileSheet &&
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
    if (open && !isMobileSheet && (!menuEl || !menuEl.contains(event.target))) {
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
    class:row-menu-active={open}
    aria-haspopup="menu"
    aria-expanded={open}
    aria-label={label}
    title={label}
    onclick={toggle}
  >
    <Ellipsis size={iconSize} aria-hidden="true" />
  </button>

  {#if open && isMobileSheet}
    <div
      class="row-sheet-backdrop"
      role="presentation"
      use:portal
      onclick={(event) => {
        if (event.target === event.currentTarget) closeSelf();
      }}
    >
      <div
        class="row-sheet"
        role="menu"
        aria-label={label}
        bind:this={menuEl}
      >
        <div class="row-sheet-handle" aria-hidden="true"></div>
        <div class="row-sheet-head">
          <span class="row-sheet-title">{sheetTitle}</span>
          <button
            type="button"
            class="icon-btn"
            aria-label="Close actions"
            onclick={closeSelf}
          >
            <X size={15} aria-hidden="true" />
          </button>
        </div>
        <div class="row-sheet-items">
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
      </div>
    </div>
  {:else if open}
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
