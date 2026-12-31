<script lang="ts">
  import { stateOf, ago, targetText, routeKey, type Exposure, type Route, type State } from '../model';
  import { store } from '../api.svelte';
  import { go } from '../router.svelte';
  import StateBadge from '../ui/StateBadge.svelte';
  import Badge from '../ui/Badge.svelte';
  import Card from '../ui/Card.svelte';
  import Segmented from '../ui/Segmented.svelte';
  import Search from '@lucide/svelte/icons/search';
  import Globe from '@lucide/svelte/icons/globe';
  import Radio from '@lucide/svelte/icons/radio';

  type Filter = 'all' | State;

  let query = $state('');
  let filter: Filter = $state('all');

  const labels: Record<Filter, string> = {
    all: 'All',
    ready: 'Ready',
    degraded: 'Degraded',
    pending: 'Not ready',
    disabled: 'Off',
  };

  const count = $derived.by(() => {
    const out: Record<Filter, number> = { all: store.exposures.length, ready: 0, degraded: 0, pending: 0, disabled: 0 };
    for (const e of store.exposures) out[stateOf(e)] += 1;
    return out;
  });

  const segments = $derived(
    (Object.keys(labels) as Filter[]).map((key) => ({ value: key, label: labels[key], count: count[key] })),
  );

  const shown = $derived(
    store.exposures.filter((e) => {
      if (filter !== 'all' && stateOf(e) !== filter) return false;
      const q = query.trim().toLowerCase();
      if (!q) return true;
      const target = targetText(e.target);
      return [e.name, e.namespace, target, ...e.routes.flatMap((r) => r.hostnames)].join(' ').toLowerCase().includes(q);
    }),
  );

  function targetOf(e: Exposure): string {
    return targetText(e.target);
  }

  // Why a Degraded Exposure is degraded; nothing for the other states, whose pill says it.
  function why(e: Exposure): string {
    if (stateOf(e) !== 'degraded') return '';
    const c = e.conditions.find((c) => c.status === 'True' && c.type === 'Degraded');
    return c?.reason ?? '';
  }
</script>

<div class="space-y-6">
  <div class="flex flex-wrap items-center justify-between gap-x-6 gap-y-4">
    <div class="flex items-baseline gap-3">
      <h1 class="text-2xl font-semibold tracking-tight">Exposures</h1>
      <p class="tnum text-sm text-muted-foreground">Updated {ago(new Date(store.updated).toISOString())}</p>
    </div>
    <label class="relative block w-full sm:w-72">
      <Search size={16} strokeWidth={1.75} class="pointer-events-none absolute top-1/2 left-3.5 -translate-y-1/2 text-muted-foreground" />
      <input
        type="search"
        placeholder="Filter"
        bind:value={query}
        class="h-10 w-full rounded-lg border border-input bg-card pr-4 pl-10 text-sm shadow-xs outline-none transition-colors placeholder:text-muted-foreground focus:border-primary focus:ring-2 focus:ring-primary/25 dark:shadow-none"
      />
    </label>
  </div>

  <Segmented bind:value={filter} options={segments} />

  <div class="hidden lg:block">
  <Card flush>
    <div class="overflow-x-auto">
      <table class="w-full text-sm">
        <thead>
          <tr class="border-b border-border text-left text-xs text-muted-foreground">
            <th class="px-5 py-3 font-medium">Name</th>
            <th class="px-5 py-3 font-medium">Routes</th>
            <th class="hidden px-5 py-3 font-medium xl:table-cell">Target</th>
            <th class="hidden px-5 py-3 font-medium min-[1440px]:table-cell">Scope</th>
            <th class="px-5 py-3 font-medium">State</th>
            <th class="tnum hidden px-5 py-3 text-right font-medium min-[1440px]:table-cell">Age</th>
          </tr>
        </thead>
        <tbody class="divide-y divide-border">
          {#each shown as e (e.namespace + e.name)}
            <tr
              class="cursor-pointer transition-colors hover:bg-muted/60"
              onclick={() => go(`/exposures/${e.namespace}/${e.name}`)}
            >
              <td class="px-5 py-3">
                <span class="block max-w-56 truncate">
                  <span class="font-medium">{e.name}</span>
                  <span class="ml-2 text-xs text-muted-foreground">{e.namespace}</span>
                </span>
              </td>
              <td class="px-5 py-3">
                <span class="flex flex-wrap items-center gap-x-4 gap-y-1">
                  {#each e.routes.slice(0, 2) as r (routeKey(r))}
                    <span class="flex min-w-0 items-center gap-2">
                      {#if r.protocol === 'HTTPS'}
                        <Globe size={14} strokeWidth={1.75} class="shrink-0 text-muted-foreground" />
                        <span class="truncate">{r.hostnames[0] ?? r.service}</span>
                      {:else}
                        <Radio size={14} strokeWidth={1.75} class="shrink-0 text-muted-foreground" />
                        <span>{r.name || r.service}</span>
                        <span class="tnum text-muted-foreground">:{r.port}</span>
                      {/if}
                    </span>
                  {/each}
                  {#if e.routes.length === 0}
                    <span class="text-muted-foreground">addresses only</span>
                  {/if}
                  {#if e.routes.length > 2}
                    <span class="tnum text-xs text-muted-foreground">+{e.routes.length - 2}</span>
                  {/if}
                </span>
              </td>
              <td class="tnum hidden px-5 py-3 font-mono text-xs leading-6 whitespace-nowrap xl:table-cell">{targetOf(e)}</td>
              <td class="hidden px-5 py-3 min-[1440px]:table-cell">
                <Badge>{e.routes.some((r: Route) => r.scopes.includes('external')) ? 'in + out' : 'in'}</Badge>
              </td>
              <td class="px-5 py-3 whitespace-nowrap">
                <span class="flex items-center gap-2">
                  <StateBadge state={stateOf(e)} />
                  {#if why(e)}
                    <span class="text-xs text-muted-foreground">{why(e)}</span>
                  {/if}
                </span>
              </td>
              <td class="tnum hidden px-5 py-3 text-right whitespace-nowrap text-muted-foreground min-[1440px]:table-cell">{ago(e.created)}</td>
            </tr>
          {/each}
          {#if shown.length === 0}
            <tr>
              <td colspan="6" class="px-5 py-16 text-center text-muted-foreground">Nothing matches.</td>
            </tr>
          {/if}
        </tbody>
      </table>
    </div>
  </Card>
  </div>
</div>

<ul class="space-y-2 lg:hidden">
  {#each shown as e (e.namespace + e.name)}
    <li>
      <button
        class="w-full rounded-xl border border-border bg-card px-5 py-3 text-left shadow-xs transition-colors active:bg-muted/60 dark:shadow-none"
        onclick={() => go(`/exposures/${e.namespace}/${e.name}`)}
      >
        <span class="flex items-center justify-between gap-4">
          <span class="min-w-0 truncate">
            <span class="font-medium">{e.name}</span>
            <span class="ml-2 text-xs text-muted-foreground">{e.namespace}</span>
          </span>
          <StateBadge state={stateOf(e)} />
        </span>
        <span class="mt-1 flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground">
          <span class="tnum">{targetOf(e)}</span>
          {#each e.routes as r (routeKey(r))}
            <span class="flex min-w-0 items-center gap-1">
              {#if r.protocol === 'HTTPS'}
                <Globe size={14} strokeWidth={1.75} class="shrink-0" />
                <span class="truncate">{r.hostnames[0] ?? r.service}</span>
              {:else}
                <Radio size={14} strokeWidth={1.75} class="shrink-0" />
                <span>{r.name || r.service}:{r.port}</span>
              {/if}
            </span>
          {/each}
          {#if e.routes.length === 0}
            <span>addresses only</span>
          {/if}
        </span>
      </button>
    </li>
  {/each}
  {#if shown.length === 0}
    <li class="rounded-xl border border-border bg-card py-16 text-center text-muted-foreground shadow-xs dark:shadow-none">Nothing matches.</li>
  {/if}
</ul>
