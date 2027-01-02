<script lang="ts">
  import type { Snippet } from 'svelte';

  let {
    title = '',
    children,
    flush = false,
  }: { title?: string; children: Snippet; flush?: boolean } = $props();
</script>

<section class="flex flex-col rounded-card border border-border bg-card">
  {#if title}
    <header class="flex h-12 shrink-0 items-center px-4">
      <h2 class="text-base font-semibold tracking-tight">{title}</h2>
    </header>
  {/if}
  <div class="min-w-0 flex-1 {flush ? '' : 'p-4'}">
    {@render children()}
  </div>
</section>
