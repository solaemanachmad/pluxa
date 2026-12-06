<script>
  import { CircleAlert, CircleCheck, Info, X } from '@lucide/svelte';
  import { notifications, dismissNotification, pauseNotification, resumeNotification } from './notifications.js';
</script>

<div class="notification-stack">
  {#each $notifications as item (item.id)}
    <section class="notification" aria-label="Notification" class:error={item.type === 'error'}
      onpointerenter={() => pauseNotification(item.id)}
      onpointerleave={event => {
        if (!event.currentTarget.contains(document.activeElement)) resumeNotification(item);
      }}
      onfocusin={() => pauseNotification(item.id)}
      onfocusout={event => {
        if (!event.currentTarget.contains(event.relatedTarget) && !event.currentTarget.matches(':hover')) resumeNotification(item);
      }}>
      <div class="notification-content" role={item.type === 'error' ? 'alert' : 'status'}>
        {#if item.type === 'error'}
          <CircleAlert size={18} aria-hidden="true" />
        {:else if item.type === 'info'}
          <Info size={18} aria-hidden="true" />
        {:else}
          <CircleCheck size={18} aria-hidden="true" />
        {/if}
        <span>{item.message}</span>
      </div>
      <button type="button" class="icon-btn" aria-label="Dismiss notification" onclick={() => dismissNotification(item.id)}>
        <X size={16} aria-hidden="true" />
      </button>
    </section>
  {/each}
</div>

<style>
  .notification-stack {
    position: fixed;
    z-index: 12000;
    inset-block-start: max(12px, env(safe-area-inset-top));
    inset-inline-end: max(12px, env(safe-area-inset-right));
    inline-size: min(390px, calc(100% - 24px));
    display: grid;
    gap: 8px;
    pointer-events: none;
  }
  .notification {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: center;
    gap: 8px;
    padding: 8px 8px 8px 14px;
    border: 1px solid var(--border);
    border-radius: 14px;
    background: var(--surface);
    color: var(--text);
    box-shadow: 0 8px 26px rgb(0 0 0 / 18%);
    pointer-events: auto;
  }
  .notification-content { display: flex; gap: 10px; align-items: flex-start; font-size: 13px; }
  .notification-content :global(svg) { flex: none; color: var(--text-secondary); }
  .error .notification-content :global(svg) { color: var(--red); }
  .notification-content span { overflow-wrap: anywhere; }
  .notification button { width: 44px; height: 44px; }
</style>
