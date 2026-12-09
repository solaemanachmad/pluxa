<script>
  let {
    items = [],
    value,
    onChange,
    ariaLabel = 'Tabs',
    maxWidth = undefined,
    className = '',
  } = $props();
</script>

<div
  class={`mode-segment ${className}`.trim()}
  style:max-width={maxWidth}
  style:grid-template-columns={`repeat(${items.length}, minmax(0, 1fr))`}
  role="tablist"
  aria-label={ariaLabel}
>
  {#each items as item (item.id)}
    {@const Icon = item.icon}
    <button
      type="button"
      role="tab"
      aria-selected={value === item.id}
      class="mode-opt"
      class:active={value === item.id}
      onclick={() => onChange(item.id)}
    >
      {#if Icon}
        <Icon size={13} aria-hidden="true" />
      {/if}
      <span>{item.label}</span>
      {#if item.badge > 0}
        <span class="tab-count-badge">{item.badge}</span>
      {/if}
    </button>
  {/each}
</div>
