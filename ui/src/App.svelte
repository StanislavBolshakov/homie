<script lang="ts">
  import { theme } from './lib/state.svelte';
  import { place } from './lib/router.svelte';
  import { store } from './lib/api.svelte';
  import Shell from './lib/Shell.svelte';
  import Exposures from './lib/pages/Exposures.svelte';
  import Exposure from './lib/pages/Exposure.svelte';
  import Events from './lib/pages/Events.svelte';
  import Config from './lib/pages/Config.svelte';

  const here = $derived(place());
  const current = $derived(
    here.page === 'exposure'
      ? store.exposures.find((e) => e.namespace === here.namespace && e.name === here.name)
      : undefined,
  );
  const title = $derived(
    here.page === 'exposure'
      ? here.name
      : { exposures: 'Exposures', events: 'Events', config: 'Configuration' }[here.page],
  );

  $effect(() => {
    document.documentElement.classList.toggle('dark', theme.dark);
  });

  $effect(() => {
    document.title = `${title} · HOMIE`;
  });
</script>

<Shell>
  {#if !store.loaded}
    <p class="py-16 text-center text-sm text-muted-foreground">
      {store.failing ? 'HOMIE is not answering.' : 'Loading…'}
    </p>
  {:else if here.page === 'exposure' && current}
    <Exposure exposure={current} />
  {:else if here.page === 'events'}
    <Events />
  {:else if here.page === 'config' && store.settings}
    <Config />
  {:else}
    <Exposures />
  {/if}
</Shell>
