<script lang="ts">
  import { store, useEvents } from '../api.svelte';
  import { go, pathOf } from '../router.svelte';
  import { ago, moment } from '../model';
  import Segmented from '../ui/Segmented.svelte';
  import CircleX from '@lucide/svelte/icons/circle-x';
  import Info from '@lucide/svelte/icons/info';
  import Search from '@lucide/svelte/icons/search';

  type Kind = 'all' | 'Warning' | 'Normal';
  let kind: Kind = $state('all');
  let query = $state('');

  // The clock the ages are read on.
  let now = $state(Date.now());
  $effect(() => {
    const tick = setInterval(() => (now = Date.now()), 30_000);
    return () => clearInterval(tick);
  });

  const counts = $derived({
    all: store.events.length,
    Warning: store.events.filter((event) => event.type === 'Warning').length,
    Normal: store.events.filter((event) => event.type === 'Normal').length,
  });
  const segments = $derived<{ value: Kind; label: string; count: number }[]>([
    { value: 'all', label: 'All', count: counts.all },
    { value: 'Warning', label: 'Warnings', count: counts.Warning },
    { value: 'Normal', label: 'Normal', count: counts.Normal },
  ]);
  // The events of the kind chosen that the search finds, by object, reason or message.
  const shown = $derived.by(() => {
    const search = query.trim().toLowerCase();
    return store.events.filter(
      (event) =>
        (kind === 'all' || event.type === kind) &&
        (!search || [event.object, event.reason, event.message].join(' ').toLowerCase().includes(search)),
    );
  });

  // The object of an event, where the registry shows its Exposure.
  function open(object: string): string {
    const [namespace, name] = object.split('/');
    return pathOf('all', namespace, name);
  }

  $effect(() => useEvents());
</script>

<div class="mb-4 flex flex-wrap items-center gap-3">
  <Segmented value={kind} options={segments} onSelect={(next) => (kind = next)} />
  <label class="flex w-[300px] max-w-full flex-1 items-center gap-2 rounded-control border border-border bg-card px-3 py-2 text-faint max-[650px]:w-full max-[650px]:basis-full min-[1024px]:flex-none min-[1024px]:w-[360px]">
    <Search size={16} strokeWidth={1.75} aria-hidden="true" />
    <input
      type="search"
      aria-label="Search by object, reason or message"
      placeholder="Search by object, reason, message…"
      bind:value={query}
      class="w-full min-w-0 bg-transparent text-sm outline-none placeholder:text-faint"
    />
  </label>
</div>

{#if store.eventsFailing}
  <p class="mb-4 rounded-control bg-degraded/10 px-3 py-2 text-sm text-degraded" role="status">
    The events could not be read: what is shown is from {ago(new Date(store.eventsUpdated).toISOString(), now)}.
  </p>
{/if}

<section class="overflow-hidden rounded-card border border-border bg-card" aria-label="Events">
  {#if shown.length === 0}
    <p class="py-10 text-center text-sm text-faint">
      {store.events.length === 0 ? 'No event yet.' : 'No event matches.'}
    </p>
  {:else}
    <ol>
      {#each shown as event (event.id)}
        {const warning = $derived(event.type === 'Warning')}
        <li class="relative flex gap-3 border-b border-border py-2.5 pr-4 pl-4 last:border-b-0 {warning ? 'bg-degraded/5' : 'hover:bg-muted'}">
          {#if warning}
            <span class="absolute inset-y-0 left-0 w-[3px] bg-degraded" aria-hidden="true"></span>
          {/if}
          <span class="mt-0.5 grid size-6 shrink-0 place-items-center {warning ? 'text-degraded' : 'text-faint'}">
            {#if warning}
              <CircleX size={16} strokeWidth={1.75} />
            {:else}
              <Info size={16} strokeWidth={1.75} />
            {/if}
          </span>
          <div class="min-w-0 flex-1">
            <div class="text-sm break-words">{event.message}</div>
            <div class="mt-0.5 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-xs text-muted-foreground">
              <span class="font-mono {warning ? 'text-degraded' : ''}">{event.reason}</span>
              <span class="text-border" aria-hidden="true">·</span>
              <button class="font-mono text-primary hover:underline" onclick={() => go(open(event.object))}>{event.object}</button>
              <span class="text-border" aria-hidden="true">·</span>
              <time class="tnum" datetime={event.at} title={new Date(event.at).toLocaleString()}>{moment(event.at, now)}</time>
              <span class="text-border" aria-hidden="true">·</span>
              <span class="tnum text-faint">{ago(event.at, now)}</span>
            </div>
          </div>
        </li>
      {/each}
    </ol>
  {/if}
</section>
