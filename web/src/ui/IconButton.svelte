<script>
  let {
    label,
    title = undefined,
    variant = 'default',
    type = 'button',
    disabled = false,
    pressed = undefined,
    expanded = undefined,
    haspopup = undefined,
    className = '',
    onclick = undefined,
    children,
  } = $props();

  const variantClass = $derived(
    variant === 'primary'
      ? 'btn-primary'
      : variant === 'danger'
        ? 'danger'
        : variant === 'emerald'
          ? 'btn-emerald'
          : ''
  );
</script>

<button
  {type}
  class={`icon-btn ${variantClass} ${className}`.trim()}
  {disabled}
  aria-label={label}
  title={title ?? label}
  aria-pressed={pressed}
  aria-expanded={expanded}
  aria-haspopup={haspopup}
  {onclick}
>
  {@render children?.()}
</button>
