<script lang="ts">
  import type { Snippet } from 'svelte';

  let {
    title = '',
    children,
    aside,
    flush = false,
  }: { title?: string; children: Snippet; aside?: Snippet; flush?: boolean } = $props();
</script>

<section class="flex flex-col rounded-xl border border-border bg-card shadow-xs dark:shadow-none">
  {#if title}
    <header class="flex h-12 shrink-0 items-center justify-between gap-4 px-5">
      <h2 class="text-base font-semibold tracking-tight">{title}</h2>
      {#if aside}
        {@render aside()}
      {/if}
    </header>
  {/if}
  <div class="min-w-0 flex-1 {flush ? '' : 'p-5'}">
    {@render children()}
  </div>
</section>
