<script>
  import { ChevronDown, ChevronRight, Plus } from '@lucide/svelte';
  import IconButton from './IconButton.svelte';

  let {
    headingId,
    title,
    count = 0,
    expanded = $bindable(false),
    embedded = false,
    canAdd = true,
    addDisabled = false,
    addLabel = 'Add account',
    onAdd = undefined,
    icon = undefined,
    children,
  } = $props();
</script>

<section
  class={embedded ? 'conn-section embedded-conn' : 'card conn-section'}
  aria-labelledby={headingId}
>
  <div class="card-head">
    <button
      type="button"
      class="collapse-head-btn"
      aria-expanded={expanded}
      onclick={() => (expanded = !expanded)}
    >
      {#if expanded}
        <ChevronDown size={15} aria-hidden="true" />
      {:else}
        <ChevronRight size={15} aria-hidden="true" />
      {/if}
      {@render icon?.()}
      <span id={headingId}>{title}</span>
      <span class="badge">{count}</span>
    </button>

    {#if canAdd && onAdd}
      <IconButton
        label={addLabel}
        variant="primary"
        disabled={addDisabled}
        onclick={onAdd}
      >
        <Plus size={16} aria-hidden="true" />
      </IconButton>
    {/if}
  </div>

  {#if expanded}
    <div class="card-body">
      {@render children?.()}
    </div>
  {/if}
</section>

<style>
  .conn-section {
    margin-bottom: 14px;
  }
  .conn-section.embedded-conn {
    margin-bottom: 0;
  }
  .collapse-head-btn {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    background: transparent;
    border: 0;
    padding: 0;
    color: inherit;
    font: inherit;
    font-weight: 600;
    font-size: 14px;
    cursor: pointer;
  }
</style>
