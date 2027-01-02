<script lang="ts">
  import type { Component, Snippet } from 'svelte';
  import type { LucideProps } from '@lucide/svelte';

  // One link of a chain: its icon on a line that runs to the next link.
  let {
    icon: Icon,
    bad = false,
    last = false,
    children,
  }: { icon: Component<LucideProps>; bad?: boolean; last?: boolean; children: Snippet } = $props();
</script>

<div class="group relative flex gap-3 {last ? '' : 'pb-3'}">
  {#if !last}
    <span class="absolute top-7 bottom-0 left-[13px] w-px bg-border" aria-hidden="true"></span>
  {/if}
  <span
    class="relative z-10 grid size-[27px] shrink-0 place-items-center rounded-full border bg-card {bad
      ? 'border-degraded bg-degraded/10 text-degraded'
      : 'border-border text-muted-foreground'}"
  >
    <Icon size={14} strokeWidth={1.75} />
  </span>
  <div class="min-w-0 flex-1 pt-0.5">
    {@render children()}
  </div>
</div>
