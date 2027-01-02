<script lang="ts">
  import type { Snippet } from 'svelte';
  import ChevronDown from '@lucide/svelte/icons/chevron-down';

  let {
    title,
    count,
    open = $bindable(false),
    children,
  }: { title: string; count?: number; open?: boolean; children: Snippet } = $props();
</script>

<details bind:open class="group border-t border-border">
  <summary class="flex min-h-12 cursor-pointer list-none items-center justify-between gap-2 px-4 py-3 text-sm text-muted-foreground transition-colors hover:bg-muted select-none [&::-webkit-details-marker]:hidden">
    <span>
      {title}
      {#if count !== undefined}<span class="tnum ml-1.5 text-xs text-faint">{count}</span>{/if}
    </span>
    <ChevronDown size={16} strokeWidth={1.75} class="transition-transform duration-200 group-open:rotate-180" />
  </summary>
  <div class="px-4 pb-3">
    {@render children()}
  </div>
</details>
