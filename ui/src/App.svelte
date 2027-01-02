<script lang="ts">
  import { place } from './lib/router.svelte';
  import { store } from './lib/api.svelte';
  import type { State } from './lib/model';
  import Shell from './lib/Shell.svelte';
  import Health from './lib/Health.svelte';
  import Publications from './lib/pages/Publications.svelte';
  import Events from './lib/pages/Events.svelte';
  import Config from './lib/pages/Config.svelte';

  // The one thing the browser keeps: the theme.
  let dark = $state(localStorage.getItem('theme') !== 'light');
  // The state the registry is filtered to, if any.
  let filter = $state<State>();

  function toggleTheme() {
    dark = !dark;
    localStorage.setItem('theme', dark ? 'dark' : 'light');
  }

  // The state is chosen again: the filter goes.
  function toggleFilter(state?: State) {
    filter = filter === state ? undefined : state;
  }

  const here = $derived(place());
  const title = $derived(
    here.page === 'publications' ? 'Publications' : here.page === 'events' ? 'Events' : 'Configuration',
  );
  const sub = $derived(
    here.page === 'publications'
      ? 'Endpoints, routes & DNS records'
      : here.page === 'events'
        ? 'Controller reconciliation events'
        : 'Controller settings',
  );

  $effect(() => {
    document.documentElement.classList.toggle('dark', dark);
  });

  $effect(() => {
    document.title = `${title} · HOMIE`;
  });
</script>

<Shell {dark} {toggleTheme} {title} {sub}>
  {#snippet health()}
    {#if here.page === 'publications' && store.loaded}
      <Health exposures={store.exposures} stale={store.failing} {filter} onFilter={toggleFilter} />
    {/if}
  {/snippet}
  {#if !store.loaded}
    <p class="py-16 text-center text-sm text-muted-foreground">
      {store.failing ? 'HOMIE is not answering.' : 'Loading…'}
    </p>
  {:else if here.page === 'events'}
    <Events />
  {:else if here.page === 'config' && store.settings}
    <Config />
  {:else if here.page === 'publications'}
    <Publications view={here.view} namespace={here.namespace} name={here.name} {filter} onFilter={toggleFilter} />
  {/if}
</Shell>
