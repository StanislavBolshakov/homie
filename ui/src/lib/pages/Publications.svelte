<script lang="ts">
  import { store } from '../api.svelte';
  import { go, pathOf } from '../router.svelte';
  import { ago, stateLabel, type State, type View } from '../model';
  import { rows, scopes, type Row } from '../publication';
  import Segmented from '../ui/Segmented.svelte';
  import Registry from './Registry.svelte';
  import Inspector from './Inspector.svelte';
  import Database from '@lucide/svelte/icons/database';
  import Search from '@lucide/svelte/icons/search';
  import X from '@lucide/svelte/icons/x';

  let {
    view,
    namespace,
    name,
    filter,
    onFilter,
  }: {
    view: View;
    namespace?: string;
    name?: string;
    // The state the registry is filtered to, and what changes it.
    filter?: State;
    onFilter: (state?: State) => void;
  } = $props();

  let query = $state('');

  // The clock of the stale line: it goes on while no answer comes.
  let now = $state(Date.now());
  $effect(() => {
    if (!store.failing) return;
    const tick = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(tick);
  });

  const listed = $derived(rows(store.exposures, view, query, filter));
  // The line that was chosen in the registry, by its key; a line of the
  // Exposure the address names when it is not among the lines, or the first.
  let picked = $state<string>();
  const pressed = $derived.by(() => {
    if (listed.some((row) => row.key === picked)) return picked;
    return listed.find((row) => row.exposure.namespace === namespace && row.exposure.name === name)?.key ?? listed[0]?.key;
  });
  // The Exposure the inspector shows: that of the line that is pressed.
  const shown = $derived(listed.find((row) => row.key === pressed)?.exposure);
  const tabs = $derived<{ value: View; label: string; count?: number }[]>([
    { value: 'all', label: 'Exposures', count: store.exposures.length },
    { value: 'web', label: 'Web' },
    { value: 'tcp', label: 'TCP' },
    { value: 'dns', label: 'DNS' },
  ]);
  const scope = $derived(scopes(store.exposures));
  const updated = $derived(ago(new Date(store.updated).toISOString(), now));

  // A line is chosen: the inspector follows, and comes into view on a narrow page.
  function choose(row: Row) {
    picked = row.key;
    go(pathOf(view, row.exposure.namespace, row.exposure.name));
    if (globalThis.innerWidth < 1024) {
      document.getElementById('inspector')?.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
    }
  }
</script>

<div class="mb-4 flex flex-wrap items-center gap-3">
  <Segmented value={view} options={tabs} onSelect={(next) => go(pathOf(next, namespace, name))} />
  <label class="flex w-[300px] max-w-full flex-1 items-center gap-2 rounded-control border border-border bg-card px-3 py-2 text-faint max-[650px]:w-full max-[650px]:basis-full min-[1024px]:flex-none min-[1024px]:w-[360px]">
    <Search size={16} strokeWidth={1.75} aria-hidden="true" />
    <input
      type="search"
      aria-label="Filter by name, hostname, port or service"
      placeholder="Filter by name, hostname, port, backend…"
      bind:value={query}
      class="w-full min-w-0 bg-transparent text-sm outline-none placeholder:text-faint"
    />
  </label>
</div>

{#if filter}
  <p class="mb-4 flex flex-wrap items-center gap-2 rounded-control bg-selected px-3 py-2 text-sm" role="status">
    <span>Showing {listed.length} {view === 'all' ? `of the ${stateLabel[filter]} Exposures` : `lines of the ${stateLabel[filter]} Exposures`}</span>
    <button class="flex items-center gap-1 rounded-chip px-1.5 py-0.5 text-xs text-muted-foreground hover:bg-muted hover:text-foreground" onclick={() => onFilter()}>
      <X size={12} strokeWidth={1.75} aria-hidden="true" />
      Show all
    </button>
  </p>
{/if}

{#if store.failing}
  <p class="mb-4 rounded-control bg-degraded/10 px-3 py-2 text-sm text-degraded" role="status">
    HOMIE is not answering: what is shown is from its last answer, {updated}.
  </p>
{/if}

<div class="grid grid-cols-[minmax(0,1.5fr)_minmax(0,1fr)] items-start gap-4 max-[1023px]:grid-cols-1">
  <!-- On a narrow page the inspector comes first: the registry under it, a choice scrolls up to it. -->
  <div class="max-[1023px]:order-2 min-w-0">
    <Registry {listed} {view} {pressed} {query} {scope} onChoose={choose} />
  </div>
  <div class="max-[1023px]:order-1 min-w-0">
    <Inspector exposure={shown} />
  </div>
</div>

<div class="mt-3 flex items-center gap-1.5 text-xs text-faint">
  <Database size={12} strokeWidth={1.75} aria-hidden="true" />
  {#if store.failing}
    <span class="text-degraded">Stale · the last answer came {updated}</span>
  {:else}
    <span>Controller · updated {updated}</span>
  {/if}
</div>
