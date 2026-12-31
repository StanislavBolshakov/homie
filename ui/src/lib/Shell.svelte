<script lang="ts">
  import type { Component, Snippet } from 'svelte';
  import type { LucideProps } from '@lucide/svelte';
  import { place, go } from './router.svelte';
  import { theme, toggleTheme } from './state.svelte';
  import { store } from './api.svelte';
  import { stateOf } from './model';
  import Layers from '@lucide/svelte/icons/layers';
  import Activity from '@lucide/svelte/icons/activity';
  import Settings2 from '@lucide/svelte/icons/settings-2';
  import Sun from '@lucide/svelte/icons/sun';
  import Moon from '@lucide/svelte/icons/moon';
  import Menu from '@lucide/svelte/icons/menu';

  type Icon = Component<LucideProps>;
  type Item = { page: string; label: string; icon: Icon; path: string };

  let { children }: { children: Snippet } = $props();
  let open = $state(false);

  const here = $derived(place());
  const degraded = $derived(store.exposures.filter((e) => stateOf(e) === 'degraded').length);
  const themeLabel = $derived(theme.dark ? 'Light theme' : 'Dark theme');

  // The page of the configuration is there when the binary serves it.
  const nav = $derived([
    { page: 'exposures', label: 'Exposures', icon: Layers, path: '/' },
    { page: 'events', label: 'Events', icon: Activity, path: '/events' },
    ...(store.settings ? [{ page: 'config', label: 'Configuration', icon: Settings2, path: '/config' }] : []),
  ] as Item[]);

  const iconButton =
    'grid size-8 place-items-center rounded-lg text-muted-foreground transition-colors hover:bg-muted hover:text-foreground';

  function active(page: string): boolean {
    return page === 'exposures' ? here.page === 'exposures' || here.page === 'exposure' : here.page === page;
  }
</script>

<div class="flex min-h-screen">
  <aside class="sticky top-0 hidden h-screen w-60 shrink-0 flex-col border-r border-border lg:flex">
    <div class="flex h-14 shrink-0 items-center gap-3 pl-5">
      <span class="grid size-8 place-items-center rounded-lg bg-primary text-xs font-bold text-primary-foreground">H</span>
      <span class="text-sm font-semibold tracking-widest">HOMIE</span>
    </div>
    <nav class="flex flex-1 flex-col gap-1 p-3">
      {#each nav as item (item.page)}
        <button
          class="flex h-10 items-center gap-3 rounded-lg pr-3 pl-2 text-left text-sm transition-colors {active(item.page) ? 'bg-muted font-medium text-foreground' : 'text-muted-foreground hover:bg-muted/60 hover:text-foreground'}"
          onclick={() => go(item.path)}
        >
          <span class="grid w-8 place-items-center"><item.icon size={16} strokeWidth={1.75} /></span>
          <span>{item.label}</span>
          {#if item.page === 'exposures' && degraded > 0}
            <span class="tnum ml-auto inline-flex h-5 items-center rounded-full bg-degraded/10 px-2 text-xs font-medium text-degraded">{degraded}</span>
          {/if}
        </button>
      {/each}
    </nav>
    <div class="shrink-0 border-t border-border p-3">
      <button
        class="flex h-10 w-full items-center gap-3 rounded-lg pr-3 pl-2 text-left text-sm text-muted-foreground transition-colors hover:bg-muted/60 hover:text-foreground"
        title={themeLabel}
        onclick={toggleTheme}
      >
        <span class="grid w-8 place-items-center">
          {#if theme.dark}
            <Sun size={16} strokeWidth={1.75} />
          {:else}
            <Moon size={16} strokeWidth={1.75} />
          {/if}
        </span>
        {theme.dark ? 'Light' : 'Dark'}
      </button>
    </div>
  </aside>

  <div class="min-w-0 flex-1">
    <header class="sticky top-0 z-10 flex h-14 items-center gap-2 border-b border-border bg-background/85 px-3 backdrop-blur lg:hidden">
      <button class={iconButton} aria-label="Menu" onclick={() => (open = !open)}>
        <Menu size={18} strokeWidth={1.75} />
      </button>
      <span class="flex items-center gap-2 text-sm font-semibold tracking-widest">
        <span class="grid size-6 place-items-center rounded-md bg-primary text-xs font-bold text-primary-foreground">H</span>
        HOMIE
      </span>
      <button class="ml-auto {iconButton}" title={themeLabel} aria-label="Theme" onclick={toggleTheme}>
        {#if theme.dark}
          <Sun size={18} strokeWidth={1.75} />
        {:else}
          <Moon size={18} strokeWidth={1.75} />
        {/if}
      </button>
    </header>
    {#if open}
      <nav class="flex flex-col gap-1 border-b border-border p-2 lg:hidden">
        {#each nav as item (item.page)}
          <button
            class="flex h-10 items-center gap-3 rounded-lg pr-3 pl-2 text-left text-sm {active(item.page) ? 'bg-muted font-medium' : 'text-muted-foreground'}"
            onclick={() => {
              open = false;
              go(item.path);
            }}
          >
            <span class="grid w-8 place-items-center"><item.icon size={16} strokeWidth={1.75} /></span>
            {item.label}
            {#if item.page === 'exposures' && degraded > 0}
              <span class="tnum ml-auto text-xs text-degraded">{degraded}</span>
            {/if}
          </button>
        {/each}
      </nav>
    {/if}
    <main class="mx-auto w-full max-w-6xl p-4 md:p-8">
      {#if store.failing}
        <p class="mb-4 rounded-lg bg-pending/10 px-3 py-2 text-xs text-pending">HOMIE is not answering: what is shown is from its last answer.</p>
      {/if}
      {@render children()}
    </main>
  </div>
</div>
