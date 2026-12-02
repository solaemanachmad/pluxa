<script>
  let { size = 22 } = $props();
</script>

<svg
  xmlns="http://www.w3.org/2000/svg"
  viewBox="0 0 112 100"
  width={size}
  height={Math.round(size * 0.9)}
  aria-hidden="true"
  style="display:block;flex-shrink:0"
>
  <path
    fill="var(--logo-primary, currentColor)"
    d="M15 83 C9 79 9 73 15 67 L70 15 C78 7 91 7 97 12 C103 16 101 22 95 28 L40 80 C32 88 21 88 15 83Z"
  />
  <path
    fill="var(--logo-accent, #7047F5)"
    d="M15 13 C22 8 34 9 42 17 L96 69 C102 75 102 81 96 85 C89 90 77 88 69 80 L15 29 C8 23 8 17 15 13Z"
  />
</svg>
