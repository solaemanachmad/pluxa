<script>
  import { tick } from 'svelte';
  import { X } from '@lucide/svelte';

  let {
    open = false,
    title = '',
    onClose,
    maxWidth = '540px',
    role = 'dialog',
    closeOnBackdrop = true,
    children,
  } = $props();

  let dialogEl = $state(null);
  let previousFocus = null;
  let backdropPointerDown = false;
  const titleId = `dialog-title-${Math.random().toString(36).slice(2, 9)}`;

  function getFocusable() {
    if (!dialogEl) return [];
    const selector = [
      'a[href]',
      'button:not([disabled])',
      'input:not([disabled])',
      'select:not([disabled])',
      'textarea:not([disabled])',
      '[tabindex]:not([tabindex="-1"])',
    ].join(',');
    return Array.from(dialogEl.querySelectorAll(selector)).filter(
      (el) => el.offsetParent !== null || el === document.activeElement
    );
  }

  function handleKeydown(event) {
    if (!open) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      onClose?.();
      return;
    }
    if (event.key !== 'Tab') return;
    const focusable = getFocusable();
    if (focusable.length === 0) {
      event.preventDefault();
      dialogEl?.focus();
      return;
    }
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    if (event.shiftKey && (document.activeElement === first || document.activeElement === dialogEl)) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first.focus();
    }
  }

  $effect(() => {
    if (!open) return;
    previousFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    tick().then(() => {
      const focusable = getFocusable();
      if (focusable.length > 0) {
        focusable[0].focus();
      } else {
        dialogEl?.focus();
      }
    });
    window.addEventListener('keydown', handleKeydown, true);
    return () => {
      window.removeEventListener('keydown', handleKeydown, true);
      if (previousFocus && document.contains(previousFocus)) {
        previousFocus.focus();
      }
      previousFocus = null;
    };
  });
</script>

{#if open}
  <div
    class="modal-backdrop"
    role="presentation"
    onpointerdown={(event) => {
      backdropPointerDown = event.target === event.currentTarget;
    }}
    onclick={(event) => {
      const shouldClose = closeOnBackdrop && backdropPointerDown && event.target === event.currentTarget;
      backdropPointerDown = false;
      if (shouldClose) onClose?.();
    }}
  >
    <div
      bind:this={dialogEl}
      class="modal-card"
      {role}
      aria-modal="true"
      aria-labelledby={titleId}
      tabindex="-1"
      style:max-width={maxWidth}
    >
      <div class="card-head">
        <h2 id={titleId}>{title}</h2>
        <button
          type="button"
          class="icon-btn"
          onclick={() => onClose?.()}
          aria-label="Close dialog"
          title="Close"
        >
          <X size={15} aria-hidden="true" />
        </button>
      </div>
      <div class="dialog-body">
        {@render children()}
      </div>
    </div>
  </div>
{/if}
