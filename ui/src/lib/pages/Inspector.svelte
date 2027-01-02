<script lang="ts">
  import { store, useEvents } from '../api.svelte';
  import { kindIcon, stateIcon } from '../icons';
  import { ago, routeKey, stateLabel, stateText, type Exposure, type Route } from '../model';
  import { backend, fault, kind, recordGroups, scopesOf } from '../publication';
  import Badge from '../ui/Badge.svelte';
  import Chip from '../ui/Chip.svelte';
  import Copy from '../ui/Copy.svelte';
  import Disclosure from '../ui/Disclosure.svelte';
  import Step from '../ui/Step.svelte';
  import CircleCheck from '@lucide/svelte/icons/circle-check';
  import Globe from '@lucide/svelte/icons/globe';
  import Lock from '@lucide/svelte/icons/lock';
  import Network from '@lucide/svelte/icons/network';
  import Plug from '@lucide/svelte/icons/plug';
  import Server from '@lucide/svelte/icons/server';

  let { exposure: e }: { exposure?: Exposure } = $props();

  let eventsOpen = $state(false);
  // The events are asked for while they are shown here.
  $effect(() => (eventsOpen ? useEvents() : undefined));

  const own = $derived(store.events.filter((event) => event.object === `${e?.namespace}/${e?.name}`));
  const behind = $derived(!!e && e.observed < e.generation);
  // The scopes the routes are made for, and what is published through them.
  const scopes = $derived(e ? scopesOf(e) : []);
  const https = $derived(e?.routes.filter((route) => route.protocol === 'HTTPS') ?? []);
  const tcp = $derived(e?.routes.filter((route) => route.protocol === 'TCP') ?? []);
  const published = $derived.by(() => {
    if (!e) return '';
    if ('addresses' in e.target) return 'DNS only';
    if (!e.routes.length) return 'No route';
    return https.length && tcp.length ? 'HTTPS + TCP' : https.length ? 'HTTPS' : 'TCP';
  });
  // The scopes, what is published through them, and the generation read.
  const said = $derived(
    e
      ? [
          e.routes.length ? (scopes.length ? scopes.join(' + ') : 'No scope') : '',
          published,
          `gen ${e.observed}${behind ? ` of ${e.generation}` : ''}`,
        ]
          .filter(Boolean)
          .join(' · ')
      : '',
  );
  // Where the ingress listens: the entry points of the routes.
  const entryPoints = $derived([...new Set(e?.routes.flatMap((route) => route.entryPoints) ?? [])]);
  // Every route, or every record of an address publication, is delivered.
  const delivered = $derived.by(() => {
    if (!e) return false;
    const states = 'addresses' in e.target ? e.records.map((record) => record.state) : e.routes.map((route) => route.state);
    return states.length > 0 && states.every((state) => state === 'ready');
  });
  const groups = $derived(e ? recordGroups(e) : []);
  const ttls = $derived([...new Set(e?.records.map((record) => record.ttl) ?? [])]);
  const spec = $derived(JSON.stringify(e?.spec, null, 2));
</script>

{#snippet value(text: string, what: string)}
  <span class="inline-flex min-w-0 max-w-full items-center gap-0.5">
    <span class="truncate font-mono text-[13px]" title={text}>{text}</span>
    <Copy value={text} label={what} />
  </span>
{/snippet}

{#snippet mark()}
  {#if delivered}
    <CircleCheck size={14} strokeWidth={1.75} class="text-ready" aria-label="delivered" />
  {/if}
{/snippet}

{#snippet chain(routes: Route[])}
  {#each routes as route, i (routeKey(route))}
    {const bad = $derived(route.state !== 'ready' ? fault(route.reason) : undefined)}
    <div class="{i ? 'mt-3 border-t border-dashed border-border pt-3' : ''}">
      <Step icon={route.protocol === 'TCP' ? Plug : Globe} bad={bad === 'route'}>
        <div class="flex flex-wrap items-center gap-1.5 leading-[27px]">
          <b class="font-mono text-[13px] font-medium">:{route.port}</b>
          <Chip text={route.protocol} tone={route.protocol} />
          {#each route.scopes as s (s)}
            <Chip text={s === 'internal' ? 'Internal' : 'External'} />
          {/each}
          {#if route.name}
            <span class="text-xs text-faint">{route.name}</span>
          {/if}
        </div>
        <div class="mt-0.5 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-xs text-muted-foreground">
          {#if route.hostnames.length}
            {#each [...new Set(route.hostnames)] as hostname (hostname)}
              {@render value(hostname, 'the hostname')}
            {/each}
          {:else}
            <span class="text-faint">{route.protocol === 'TCP' ? 'No hostname: the port alone' : 'No hostname'}</span>
          {/if}
        </div>
      </Step>
      <Step icon={Server} bad={bad === 'backend'}>
        <div class="flex items-center gap-0.5 leading-[27px]">
          {@render value(backend(route), 'the backend')}
        </div>
        <div class="mt-0.5 text-xs text-muted-foreground">Service {route.service}, port {route.servicePort}</div>
      </Step>
      <Step icon={stateIcon[route.state]} bad={bad === 'readiness'} last>
        <div class="flex flex-wrap items-center gap-1.5 leading-[27px] {stateText[route.state]}">
          <b class="text-[13px] font-medium">{stateLabel[route.state]}</b>
          {#if route.reason}
            <span class="font-mono text-xs text-muted-foreground">{route.reason}</span>
          {/if}
        </div>
        {#if route.message}
          <div class="mt-0.5 flex items-start gap-0.5 text-xs text-muted-foreground">
            <span class="min-w-0 break-words">{route.message}</span>
            <Copy value={route.message} label="the message" />
          </div>
        {/if}
        {#if route.state !== 'ready' && route.since}
          <div class="mt-0.5 text-xs text-faint">since {ago(route.since)}</div>
        {/if}
      </Step>
    </div>
  {/each}
{/snippet}

<aside
  id="inspector"
  class="scroll min-w-0 overflow-hidden rounded-card border border-border bg-card max-[1023px]:scroll-mt-2.5 lg:sticky lg:top-4 lg:max-h-[calc(100vh-2rem)] lg:overflow-y-auto"
  aria-label="Exposure details"
>
  {#if !e}
    <div class="px-4 py-10 text-center text-sm text-faint">Nothing is published.</div>
  {:else}
    {const Icon = $derived(kindIcon[kind(e)])}
    <div class="border-b border-border px-4 pt-4 pb-3.5">
      <div class="flex items-center justify-between gap-2.5">
        <div class="flex min-w-0 items-center gap-[9px]">
          <span class="grid size-[34px] shrink-0 place-items-center rounded-control border border-primary/20 bg-primary/10 text-primary">
            <Icon size={18} />
          </span>
          <div class="min-w-0">
            <h2 class="truncate text-xl leading-tight font-semibold tracking-[-0.5px]" title={e.name}>{e.name}</h2>
            <div class="mt-0.5 truncate text-xs text-faint" title="{e.namespace} / Exposure">{e.namespace} / Exposure</div>
          </div>
        </div>
        <Badge state={e.state} />
      </div>
      <div class="flex items-center gap-1.5 pt-3 text-xs text-muted-foreground">
        <Lock size={13} strokeWidth={1.75} aria-hidden="true" class="text-faint" />
        <span>{said}</span>
      </div>
    </div>

    <div class="space-y-5 px-4 py-4">
      <section aria-label="Publication path">
        <div class="mb-2 text-[11px] font-semibold tracking-[1px] text-faint uppercase">Publication path</div>
        {#if 'addresses' in e.target}
          <Step icon={kindIcon.addresses} last={e.target.addresses.length === 0}>
            <div class="flex items-center gap-1.5">
              <b class="text-[13px] leading-[27px] font-medium">Address publication</b>
              {@render mark()}
            </div>
            <div class="mt-0.5 text-xs text-muted-foreground">DNS records alone: no route is made</div>
          </Step>
          {#each e.target.addresses as address, i (address)}
            <Step icon={Server} last={i === e.target.addresses.length - 1}>
              <div class="flex items-center gap-0.5 leading-[27px]">
                {@render value(address, 'the address')}
              </div>
            </Step>
          {/each}
        {:else if e.routes.length === 0}
          <Step icon={Network} last>
            <b class="text-[13px] leading-[27px] font-medium">No route</b>
            <div class="mt-0.5 text-xs text-muted-foreground">The spec asks for none</div>
          </Step>
        {:else}
          <Step icon={Network} last={https.length + tcp.length === 0}>
            <div class="flex items-center gap-1.5">
              <b class="text-[13px] leading-[27px] font-medium">Ingress</b>
              {@render mark()}
            </div>
            <div class="mt-0.5 flex flex-wrap items-center gap-1">
              {#each entryPoints as point (point)}
                <Chip text={point} title="An entry point that serves the ports" />
              {/each}
              {#if !entryPoints.length}
                <span class="text-xs text-faint">No entry point serves the ports</span>
              {/if}
            </div>
          </Step>
          {#if https.length}
            <div class="mb-2 mt-1 text-[11px] font-semibold tracking-[1px] text-faint uppercase">HTTPS routes</div>
            {@render chain(https)}
          {/if}
          {#if tcp.length}
            <div class="mb-2 {https.length ? 'mt-4' : 'mt-1'} text-[11px] font-semibold tracking-[1px] text-faint uppercase">TCP routes</div>
            {@render chain(tcp)}
          {/if}
        {/if}
      </section>

      <section aria-label="DNS records">
        <div class="mb-2 flex items-center justify-between gap-2 text-[11px] font-semibold tracking-[1px] text-faint uppercase">
          <span>DNS records</span>
          {#if ttls.length === 1}
            <span class="tnum font-normal tracking-normal">TTL {ttls[0]}s</span>
          {/if}
        </div>
        {#if groups.length === 0}
          <div class="text-xs text-faint">No record is published.</div>
        {:else}
          {#each groups as group (group.name)}
            <div class="mb-2 rounded-control border border-border px-3 py-2 last:mb-0">
              <div class="flex items-center gap-0.5">
                {@render value(group.name, 'the record name')}
              </div>
              {#each group.types as type (type.type)}
                <div class="mt-1.5 flex flex-wrap items-center gap-x-2 gap-y-1 border-t border-border pt-1.5">
                  <Chip text={type.type} />
                  <span class="tnum text-xs text-faint">TTL {type.ttl}s</span>
                  <div class="flex min-w-0 flex-1 flex-col gap-0.5">
                    {#each type.values as entry (entry.value)}
                      <div class="flex flex-wrap items-center gap-x-1.5 gap-y-0.5">
                        {@render value(entry.value, 'the address')}
                        {#each entry.providers as held (held.provider)}
                          {const Mark = $derived(stateIcon[held.state])}
                          <span
                            class="inline-flex items-center gap-1 text-xs {stateText[held.state]}"
                            title={held.reason ? `${held.provider}: ${held.reason}` : stateLabel[held.state]}
                          >
                            <Mark size={12} strokeWidth={1.75} aria-label={stateLabel[held.state]} />
                            {held.provider}
                          </span>
                        {/each}
                      </div>
                    {/each}
                  </div>
                </div>
              {/each}
            </div>
          {/each}
        {/if}
      </section>
    </div>

    <Disclosure title="Controller conditions" count={e.conditions.length}>
      {#if e.conditions.length === 0}
        <p class="py-2 text-sm text-faint">The controller said nothing of it yet.</p>
      {:else}
        <div class="overflow-x-auto">
          <table class="w-full text-xs">
            <thead>
              <tr class="border-b border-border text-left text-faint">
                <th class="py-2 pr-3 font-medium">Type</th>
                <th class="py-2 pr-3 font-medium">Status</th>
                <th class="py-2 pr-3 font-medium">Reason</th>
                <th class="py-2 font-medium">Message</th>
                <th class="py-2 text-right font-medium">Since</th>
              </tr>
            </thead>
            <tbody>
              {#each e.conditions as condition (condition.type)}
                <tr class="border-b border-border last:border-b-0">
                  <td class="py-2 pr-3 font-mono">{condition.type}</td>
                  <td class="py-2 pr-3"><Badge tone={condition.state}>{condition.status}</Badge></td>
                  <td class="py-2 pr-3 font-mono text-muted-foreground">{condition.reason}</td>
                  <td class="max-w-56 py-2 align-top">
                    {#if condition.message}
                      <span class="flex items-start gap-0.5 text-muted-foreground">
                        <span class="min-w-0 break-words">{condition.message}</span>
                        <Copy value={condition.message} label="the message" />
                      </span>
                    {:else}
                      <span class="text-faint">—</span>
                    {/if}
                  </td>
                  <td class="tnum py-2 text-right text-muted-foreground">{ago(condition.since)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
    </Disclosure>

    <Disclosure title="Events" count={own.length} bind:open={eventsOpen}>
      {#if own.length === 0}
        <p class="py-2 text-sm text-faint">None.</p>
      {:else}
        <ul class="divide-y divide-border">
          {#each own as event (event.id)}
            <li class="flex gap-2 py-2">
              <span class="mt-[6px] size-1.5 shrink-0 rounded-full {event.type === 'Warning' ? 'bg-degraded' : 'bg-ready'}"></span>
              <div class="min-w-0">
                <div class="flex flex-wrap items-center gap-2 text-xs">
                  <span class="font-mono font-medium">{event.reason}</span>
                  <span class="text-faint">{ago(event.at)}</span>
                </div>
                <div class="mt-0.5 text-sm break-words text-muted-foreground">{event.message}</div>
              </div>
            </li>
          {/each}
        </ul>
      {/if}
    </Disclosure>

    <Disclosure title="Raw spec">
      <div class="flex items-start gap-1">
        <pre class="min-w-0 flex-1 overflow-x-auto rounded-control bg-muted p-3 font-mono text-xs leading-relaxed">{spec}</pre>
        <Copy value={spec} label="the spec" />
      </div>
    </Disclosure>
  {/if}
</aside>
