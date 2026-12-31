<script lang="ts">
  import { ago, stateOf, routeKey, type Condition, type Exposure } from '../model';
  import { store } from '../api.svelte';
  import { go } from '../router.svelte';
  import StateBadge from '../ui/StateBadge.svelte';
  import Badge from '../ui/Badge.svelte';
  import Card from '../ui/Card.svelte';
  import Disclosure from '../ui/Disclosure.svelte';
  import ArrowLeft from '@lucide/svelte/icons/arrow-left';
  import Globe from '@lucide/svelte/icons/globe';
  import Radio from '@lucide/svelte/icons/radio';
  import Clock from '@lucide/svelte/icons/clock';
  import Server from '@lucide/svelte/icons/server';

  type Tone = 'ready' | 'degraded' | 'pending' | 'off';

  let { exposure: e }: { exposure: Exposure } = $props();

  const state = $derived(stateOf(e));
  const own = $derived(store.events.filter((ev) => ev.object === `${e.namespace}/${e.name}`));
  const behind = $derived(e.observed < e.generation);
  const off = ['Disabled', 'ProviderOff', 'NotConfigured'];
  const dots: Record<Tone, string> = { ready: 'bg-ready', degraded: 'bg-degraded', pending: 'bg-pending', off: 'bg-off' };

  function byType(type: string): Condition | undefined {
    return e.conditions.find((c) => c.type === type);
  }

  function isOff(c: Condition): boolean {
    return c.status !== 'True' && off.includes(c.reason);
  }

  // A condition that is not met is red on a Degraded Exposure and amber on one that is not Ready yet.
  function toneOf(c: Condition | undefined): Tone {
    if (!c) return 'off';
    if (c.type === 'Degraded') return c.status === 'True' ? 'degraded' : 'off';
    if (c.status === 'True') return 'ready';
    if (isOff(c)) return 'off';
    return state === 'degraded' ? 'degraded' : 'pending';
  }

  const spec = $derived(JSON.stringify(e.spec, null, 2));

  const tiles = $derived([
    { label: 'Internal route', c: byType('InternalRouteReady') },
    { label: 'External route', c: byType('ExternalRouteReady') },
    { label: 'CoreDNS', c: byType('CoreDNSReady') },
    { label: 'MikroTik', c: byType('MikroTikReady') },
  ]);
</script>

<div class="space-y-8">
  <div class="space-y-4">
    <button
      class="-ml-2 flex items-center gap-2 rounded-lg px-2 py-1 text-sm text-muted-foreground transition-colors hover:text-foreground"
      onclick={() => go('/')}
    >
      <ArrowLeft size={16} strokeWidth={1.75} /> Exposures
    </button>
    <div>
      <div class="flex flex-wrap items-center justify-between gap-x-6 gap-y-2">
        <div class="flex min-w-0 items-baseline gap-3">
          <h1 class="truncate text-2xl font-semibold tracking-tight">{e.name}</h1>
          <span class="font-mono text-sm text-muted-foreground">{e.namespace}</span>
        </div>
        <StateBadge {state} />
      </div>
      <p class="tnum mt-1 text-sm text-muted-foreground">
        {e.routes.length === 0 ? 'addresses only' : `${e.routes.length} ${e.routes.length === 1 ? 'route' : 'routes'}`}
        · gen {e.observed}<span class={behind ? 'text-pending' : ''}>{behind ? ` of ${e.generation}` : ''}</span>
        · {ago(e.created)}
      </p>
    </div>
  </div>

  <div
    class="grid grid-cols-2 gap-4 lg:grid-cols-4 lg:divide-x lg:divide-border lg:overflow-hidden lg:rounded-xl lg:border lg:border-border lg:bg-card lg:shadow-xs dark:lg:shadow-none"
  >
    {#each tiles as tile (tile.label)}
      <div class="min-w-0 rounded-xl border border-border bg-card px-4 py-4 lg:rounded-none lg:border-0 lg:px-5 lg:py-5">
        <div class="text-xs font-medium tracking-wider text-muted-foreground uppercase">{tile.label}</div>
        <div class="mt-3 flex items-center gap-2">
          <span class="size-1.5 shrink-0 rounded-full {dots[toneOf(tile.c)]}"></span>
          <span class="truncate text-sm font-medium">{tile.c?.reason ?? '—'}</span>
        </div>
        <div class="mt-1 text-xs text-muted-foreground sm:truncate" title={tile.c?.message}>{tile.c?.message || '—'}</div>
      </div>
    {/each}
  </div>

  {#if 'addresses' in e.target}
    <Card title="Addresses" flush>
      <ul class="divide-y divide-border border-t border-border">
        {#each e.target.addresses as address (address)}
          <li class="flex items-center gap-3 px-5 py-3">
            <Server size={16} strokeWidth={1.75} class="shrink-0 text-muted-foreground" />
            <span class="font-mono text-sm">{address}</span>
            <Badge>{address.includes(':') ? 'AAAA' : 'A'}</Badge>
          </li>
        {/each}
      </ul>
    </Card>
  {:else}
    <Card title="Routes" flush>
      <ul class="divide-y divide-border border-t border-border">
        {#each e.routes as r (routeKey(r))}
          <li class="grid gap-2 px-5 py-4 md:grid-cols-[1fr_auto] md:items-center">
            <div class="min-w-0">
              <div class="flex flex-wrap items-center gap-3">
                {#if r.protocol === 'HTTPS'}
                  <Globe size={16} strokeWidth={1.75} class="shrink-0 text-muted-foreground" />
                {:else}
                  <Radio size={16} strokeWidth={1.75} class="shrink-0 text-muted-foreground" />
                {/if}
                <span class="font-medium">{r.name || r.service}</span>
                <Badge>{r.protocol}</Badge>
                <span class="tnum whitespace-nowrap">{r.port} → <span class="text-muted-foreground">{r.service}</span></span>
                {#if r.protocol === 'HTTPS' && r.hostnames.length}
                  <span class="min-w-0 truncate text-muted-foreground">{r.hostnames.join(', ')}</span>
                {/if}
                {#each r.scopes as s (s)}
                  <Badge>{s}</Badge>
                {/each}
              </div>
              {#if r.state !== 'ready'}
                <p class="mt-2 text-xs text-muted-foreground">{r.reason ? `${r.reason}: ${r.message}` : r.message}</p>
              {/if}
            </div>
            <div class="flex items-center gap-4">
              <StateBadge state={r.state} />
              {#if r.state !== 'disabled' && r.since}
                <span class="tnum flex items-center gap-2 text-xs text-muted-foreground">
                  <Clock size={14} strokeWidth={1.75} />
                  <span class="whitespace-nowrap">since {ago(r.since)}</span>
                </span>
              {/if}
            </div>
          </li>
        {/each}
      </ul>
    </Card>
  {/if}

  <Card title="Conditions" flush>
    <div class="overflow-x-auto">
      <table class="w-full text-sm">
        <thead>
          <tr class="border-b border-border text-left text-xs text-muted-foreground">
            <th class="px-5 py-3 font-medium">Type</th>
            <th class="px-5 py-3 font-medium">Status</th>
            <th class="px-5 py-3 font-medium">Reason</th>
            <th class="px-5 py-3 font-medium">Message</th>
            <th class="tnum hidden px-5 py-3 text-right font-medium sm:table-cell">Since</th>
          </tr>
        </thead>
        <tbody class="divide-y divide-border">
          {#each e.conditions as c (c.type)}
            <tr>
              <td class="px-5 py-3 font-mono text-xs leading-6">{c.type}</td>
              <td class="px-5 py-3"><Badge tone={toneOf(c)}>{c.status}</Badge></td>
              <td class="px-5 py-3 font-mono text-xs leading-6 text-muted-foreground">{c.reason}</td>
              <td class="px-5 py-3">{c.message || '—'}</td>
              <td class="tnum hidden px-5 py-3 text-right text-muted-foreground sm:table-cell">{ago(c.since)}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  </Card>

  <div class="grid gap-8 lg:grid-cols-2">
    <Card title="Records" flush>
      {#if e.records.length === 0}
        <p class="grid flex-1 place-items-center py-10 text-sm text-muted-foreground">None.</p>
      {:else}
        <table class="w-full text-sm">
          <tbody class="divide-y divide-border border-t border-border">
            {#each e.records as rec (rec.provider + rec.name + rec.type)}
              <tr>
                <td class="px-5 py-3"><Badge>{rec.provider}</Badge></td>
                <td class="px-5 py-3 font-mono text-xs leading-6">{rec.name}</td>
                <td class="px-5 py-3 font-mono text-xs leading-6 text-muted-foreground">{rec.type}</td>
                <td class="tnum px-5 py-3 text-right text-muted-foreground">TTL {rec.ttl}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}
    </Card>
    <Card title="Events" flush>
      {#if own.length === 0}
        <p class="grid flex-1 place-items-center py-10 text-sm text-muted-foreground">None.</p>
      {:else}
        <ul class="divide-y divide-border border-t border-border">
          {#each own as ev (ev.id)}
            <li class="flex gap-2 px-5 py-3">
              <span class="grid h-4 w-4 shrink-0 place-items-center">
                <span class="size-1.5 rounded-full {ev.type === 'Warning' ? 'bg-degraded' : 'bg-ready'}"></span>
              </span>
              <div class="min-w-0">
                <div class="flex flex-wrap items-center gap-2 text-xs">
                  <span class="font-mono font-medium">{ev.reason}</span>
                  <span class="text-muted-foreground">{ago(ev.at)}</span>
                </div>
                <div class="mt-1 text-sm text-muted-foreground">{ev.message}</div>
              </div>
            </li>
          {/each}
        </ul>
      {/if}
    </Card>
  </div>

  <Disclosure title="Spec">
    <pre class="overflow-x-auto rounded-lg bg-muted/60 p-4 font-mono text-xs leading-relaxed">{spec}</pre>
  </Disclosure>
</div>
