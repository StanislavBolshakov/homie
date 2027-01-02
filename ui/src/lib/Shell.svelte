<script lang="ts">
  import type { Component, Snippet } from 'svelte';
  import type { LucideProps } from '@lucide/svelte';
  import { go, place } from './router.svelte';
  import Activity from '@lucide/svelte/icons/activity';
  import Layers from '@lucide/svelte/icons/layers';
  import Lock from '@lucide/svelte/icons/lock';
  import Moon from '@lucide/svelte/icons/moon';
  import Settings2 from '@lucide/svelte/icons/settings-2';
  import Sun from '@lucide/svelte/icons/sun';
  import Waypoints from '@lucide/svelte/icons/waypoints';

  type Icon = Component<LucideProps>;
  type Item = {
    page: 'publications' | 'events' | 'config';
    label: string;
    icon: Icon;
    path: string;
  };

  let {
    dark,
    toggleTheme,
    title,
    sub,
    health,
    children,
  }: {
    dark: boolean;
    toggleTheme: () => void;
    title: string;
    sub: string;
    // What says how the whole is, at the right of the title.
    health?: Snippet;
    children: Snippet;
  } = $props();

  const nav: Item[] = [
    { page: 'publications', label: 'Publications', icon: Layers, path: '/' },
    { page: 'events', label: 'Events', icon: Activity, path: '/events' },
    { page: 'config', label: 'Config', icon: Settings2, path: '/config' },
  ];

  const here = $derived(place());
</script>

<header class="border-b border-border bg-sunken">
  <div class="wrap flex min-h-16 flex-wrap items-center gap-x-[26px] gap-y-1 py-3 max-[850px]:gap-x-3.5 max-[650px]:gap-2">
    <a href="#/" class="flex items-center gap-[9px] whitespace-nowrap">
      <span class="mark grid size-[30px] place-items-center rounded-control bg-accent text-accent-foreground">
        <Waypoints size={18} />
      </span>
      <span class="text-[15px] font-bold tracking-[1.9px]">HOMIE</span>
    </a>
    <nav aria-label="Main navigation" class="flex flex-wrap items-center gap-[19px] max-[850px]:gap-3 max-[650px]:ml-auto">
      {#each nav as item (item.page)}
        <button
          class="flex items-center gap-1.5 py-2 text-sm font-medium whitespace-nowrap transition-colors {here.page === item.page ? 'text-primary' : 'text-muted-foreground hover:text-foreground'}"
          aria-current={here.page === item.page ? 'page' : undefined}
          onclick={() => go(item.path)}
        >
          <item.icon size={16} strokeWidth={1.75} aria-hidden="true" />
          {item.label}
        </button>
      {/each}
    </nav>
    <div class="ml-auto flex items-center gap-[7px] text-xs whitespace-nowrap text-muted-foreground max-[650px]:ml-0">
      <button
        class="grid size-8 place-items-center rounded-control transition-colors hover:bg-muted hover:text-foreground"
        title={dark ? 'Light theme' : 'Dark theme'}
        aria-label="Theme"
        onclick={toggleTheme}
      >
        {#if dark}
          <Sun size={16} strokeWidth={1.75} />
        {:else}
          <Moon size={16} strokeWidth={1.75} />
        {/if}
      </button>
      <Lock size={16} strokeWidth={1.75} aria-hidden="true" class="text-faint max-[650px]:hidden" />
      <span class="max-[650px]:hidden">Internal <span class="text-border">/</span> Read only</span>
    </div>
  </div>
</header>

<div class="wrap pt-[26px] pb-5 max-[850px]:pt-5">
  <div class="mb-5 flex flex-wrap items-start justify-between gap-4 max-[650px]:mb-4 max-[650px]:gap-2">
    <div>
      <h1 class="text-[32px] leading-[1.12] font-semibold tracking-[-1.3px] max-[650px]:text-[26px]">{title}</h1>
      <p class="mt-2 text-sm text-muted-foreground">{sub}</p>
    </div>
    {#if health}
      {@render health()}
    {/if}
  </div>
  {@render children()}
</div>
