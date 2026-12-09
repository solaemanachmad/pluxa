<script>
  let {
    label = undefined,
    labelledBy = undefined,
    className = '',
    headerClass = '',
    header = undefined,
    children,
  } = $props();
</script>

<section
  class={`card page-card ${className}`.trim()}
  aria-label={label}
  aria-labelledby={labelledBy}
>
  {#if header}
    <div class={`card-head page-card-head ${headerClass}`.trim()}>
      {@render header()}
    </div>
  {/if}
  {@render children?.()}
</section>
