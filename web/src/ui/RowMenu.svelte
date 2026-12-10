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
      const mobile = window.innerWidth <= 720;
      const topMargin = 12;
      const bottomMargin = mobile ? 84 : 12;
      const rowHeight = mobile ? 38 : 34;
      const estimatedHeight = Math.min(340, items.length * rowHeight + 12);
      const canPlaceLeft = rect.left >= 156;
      const right = canPlaceLeft
        ? Math.max(12, Math.round(window.innerWidth - rect.left + 8))
        : Math.max(12, Math.round(window.innerWidth - rect.right));
      const spaceBelow = window.innerHeight - rect.top - bottomMargin;
      const spaceAbove = rect.bottom - topMargin;

      if (canPlaceLeft) {
        if (spaceBelow >= estimatedHeight || spaceBelow >= spaceAbove) {
          const maxTop = Math.max(topMargin, window.innerHeight - estimatedHeight - bottomMargin);
          const top = Math.max(topMargin, Math.min(Math.round(rect.top), maxTop));
          menuStyle = `position:fixed;right:${right}px;top:${top}px;bottom:auto;z-index:200;`;
        } else {
          const bottom = Math.max(
            bottomMargin,
            Math.round(window.innerHeight - rect.bottom)
          );
          menuStyle = `position:fixed;right:${right}px;bottom:${bottom}px;top:auto;z-index:200;`;
        }
      } else {
        const openUp =
          window.innerHeight - rect.bottom - bottomMargin < estimatedHeight &&
          rect.top > window.innerHeight - rect.bottom;
        if (openUp) {
          const bottom = Math.max(bottomMargin, Math.round(window.innerHeight - rect.top + 4));
          menuStyle = `position:fixed;right:${right}px;bottom:${bottom}px;top:auto;z-index:200;`;
        } else {
          const top = Math.max(topMargin, Math.round(rect.bottom + 4));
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
    class:row-menu-active={open}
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
        {@const Icon = item.icon}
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
          {#if Icon}
            <Icon size={14} aria-hidden="true" style="flex-shrink:0;opacity:0.82" />
          {/if}
          <span>{item.label}</span>
        </button>
      {/each}
    </div>
  {/if}
</div>
