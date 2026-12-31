<script lang="ts">
  import type { Snippet } from 'svelte';
  import ChevronDown from '@lucide/svelte/icons/chevron-down';

  let { title, children }: { title: string; children: Snippet } = $props();
</script>

<details class="group rounded-xl border border-border bg-card shadow-xs dark:shadow-none">
  <summary class="flex h-12 cursor-pointer list-none items-center justify-between rounded-xl px-5 text-base font-semibold tracking-tight transition-colors select-none hover:bg-muted/40 [&::-webkit-details-marker]:hidden">
    {title}
    <ChevronDown size={16} strokeWidth={1.75} class="text-muted-foreground transition-transform duration-200 group-open:rotate-180" />
  </summary>
  <div class="px-5 pb-5">
    {@render children()}
  </div>
</details>
