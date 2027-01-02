<script lang="ts">
  import { kindIcon } from '../icons';
  import { stateDot, stateLabel, stateText, type Exposure, type State, type View } from '../model';
  import { backend, counted, hostnames, kind, scopesOf, stateOf, trouble, type Row } from '../publication';
  import Chip from '../ui/Chip.svelte';

  let {
    listed,
    view,
    pressed,
    query,
    scope,
    onChoose,
  }: {
    listed: Row[];
    view: View;
    // The key of the line the inspector shows.
    pressed?: string;
    query: string;
    scope: string;
    onChoose: (row: Row) => void;
  } = $props();

  const HEADERS: Record<View, [string, string, string]> = {
    all: ['Exposure', 'Hostname · routes · backend', 'Status'],
    web: ['Hostname', 'Exposure · backend', 'Status'],
    tcp: ['Port · entrypoint', 'Exposure · backend', 'Status'],
    dns: ['DNS record', 'Provider · TTL · value', 'Status'],
  };
  // The three columns of a line, at every width the page has.
  const GRID =
    'grid-cols-[minmax(120px,.8fr)_minmax(180px,1.6fr)_76px] max-[850px]:grid-cols-[minmax(80px,.8fr)_minmax(110px,1.2fr)_76px] max-[650px]:grid-cols-[minmax(80px,.8fr)_minmax(120px,1.3fr)_76px] max-[380px]:grid-cols-[minmax(70px,.8fr)_minmax(100px,1.3fr)_76px]';
  const COLUMNS = `grid ${GRID} items-center gap-3 max-[850px]:gap-2`;

  let list: HTMLDivElement | undefined = $state();

  // The pressed line comes into view when the address names it: on a wide page, where the registry is beside the inspector.
  $effect(() => {
    const key = pressed;
    if (!key || globalThis.innerWidth < 1024) return;
    list?.querySelector<HTMLElement>('[data-row][aria-pressed="true"]')?.scrollIntoView({ block: 'nearest' });
  });

  // The arrow, Home and End keys walk the lines: the focus follows them.
  function walk(event: KeyboardEvent, index: number) {
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    const to = event.key === 'Home' ? 0 : event.key === 'End' ? listed.length - 1 : step ? index + step : undefined;
    if (to === undefined) return;
    const lines = (event.currentTarget as HTMLElement).parentElement?.querySelectorAll<HTMLButtonElement>('[data-row]');
    lines?.item(Math.max(0, Math.min(listed.length - 1, to)))?.focus();
    event.preventDefault();
  }

  // The HTTPS route of an Exposure, and its TCP routes.
  function https(e: Exposure) {
    return e.routes.find((route) => route.protocol === 'HTTPS');
  }
  function tcp(e: Exposure) {
    return e.routes.filter((route) => route.protocol === 'TCP');
  }
  // How many routes a line of the view Exposures names; the rest are counted.
  const SHOWN = 2;
</script>

{#snippet mono(text: string)}
  <span class="font-mono">{text}</span>
{/snippet}

{#snippet count(text: string)}
  <span class="rounded-chip bg-muted px-1.5 py-px text-xs whitespace-nowrap text-muted-foreground">{text}</span>
{/snippet}

{#snippet scopes(e: Exposure)}
  <span class="contents max-[650px]:hidden">
    {#each scopesOf(e) as s (s)}
      <Chip text={s === 'internal' ? 'Internal' : 'External'} title="The routes are made for the {s} publication" />
    {/each}
  </span>
{/snippet}

{#snippet arrow()}
  <span class="text-faint" aria-hidden="true">→</span>
{/snippet}

{#snippet title(text: string, monoTitle = false)}
  <strong class="block truncate text-[13px] leading-[1.35] font-semibold {monoTitle ? 'font-mono font-medium' : ''}" title={text}>{text}</strong>
{/snippet}

{#snippet wrong(text: string, state: State)}
  {#if text}
    <span class="mt-1 block truncate text-xs {stateText[state]}" title={text}>{text}</span>
  {/if}
{/snippet}

{#snippet status(state: State)}
  <span class="flex items-center justify-end gap-1.5 text-xs whitespace-nowrap {stateText[state]}">
    <span class="block size-1.5 rounded-full {stateDot[state]}"></span>
    {stateLabel[state]}
  </span>
{/snippet}

<section class="min-w-0 overflow-hidden rounded-card border border-border bg-card" aria-label="Publication registry">
  <div class="{COLUMNS} border-b border-border bg-sunken px-4 py-2.5 text-xs font-medium text-faint max-[850px]:px-3">
    <span>{HEADERS[view][0]}</span>
    <span>{HEADERS[view][1]}</span>
    <span class="text-right">{HEADERS[view][2]}</span>
  </div>

  <div aria-live="polite" bind:this={list}>
    {#each listed as row, index (row.key)}
      {const e = $derived(row.exposure)}
      {const state = $derived(stateOf(row))}
      {const chosen = $derived(row.key === pressed)}
      {const Icon = $derived(kindIcon[kind(e)])}
      <button
        data-row
        class="{COLUMNS} relative min-h-[60px] w-full border-b border-border px-4 py-2.5 text-left transition-colors last:border-b-0 hover:bg-muted max-[850px]:px-3 {chosen ? 'row-chosen bg-selected' : ''}"
        aria-pressed={chosen}
        onclick={() => onChoose(row)}
        onkeydown={(event) => walk(event, index)}
      >
        {#if view === 'all'}
          <span class="flex min-w-0 items-center gap-[9px] max-[850px]:gap-1.5">
            <span class="grid size-[30px] shrink-0 place-items-center rounded-control border border-border bg-muted text-muted-foreground max-[850px]:hidden {chosen ? 'border-primary/25 bg-primary/10 text-primary' : ''}">
              <Icon size={16} />
            </span>
            <span class="min-w-0">
              {@render title(e.name)}
              <span class="mt-0.5 block truncate text-xs text-faint" title={e.namespace}>{e.namespace}</span>
            </span>
          </span>
          <span class="min-w-0">
            {#if 'addresses' in e.target}
              {@render title('Addresses')}
              <span class="under">
                <Chip text="DNS" title="Records alone: no route" />
                <span class="truncate font-mono" title={e.target.addresses.join(', ')}>{e.target.addresses.join(', ')}</span>
              </span>
            {:else if e.routes.length === 0}
              {@render title('No hostname')}
              <span class="under">
                <span class="text-faint">Nothing is published</span>
              </span>
            {:else}
              {@render title(hostnames(e)[0] ?? 'No hostname')}
              <span class="under">
                {#if hostnames(e).length > 1}
                  {@render count(`+${hostnames(e).length - 1} hostnames`)}
                {/if}
                {#if 'routes' in e.target}
                  {#each e.routes.slice(0, SHOWN) as route (route.name + route.port)}
                    <Chip text={route.protocol} tone={route.protocol} />
                    {@render mono(`:${route.port}`)}
                    {@render arrow()}
                    {@render mono(backend(route))}
                  {/each}
                  {#if e.routes.length > SHOWN}
                    {@render count(`+${e.routes.length - SHOWN} routes`)}
                  {/if}
                {:else}
                  {#if https(e)}
                    <Chip text="HTTPS" tone="HTTPS" />
                    {@render mono(`:${https(e)!.port}`)}
                    {@render arrow()}
                    {@render mono(backend(https(e)!))}
                  {/if}
                  {#each tcp(e).slice(0, https(e) ? 1 : SHOWN) as route (route.port)}
                    <Chip text="TCP" tone="TCP" />
                    {@render mono(`:${route.port}`)}
                    {#if !https(e)}
                      {@render arrow()}
                      {@render mono(backend(route))}
                    {/if}
                  {/each}
                  {#if tcp(e).length > (https(e) ? 1 : SHOWN)}
                    {@render count(`+${tcp(e).length - (https(e) ? 1 : SHOWN)} routes`)}
                  {/if}
                {/if}
                {@render scopes(e)}
              </span>
            {/if}
            {@render wrong(trouble(e, state), state)}
          </span>
        {:else if view === 'web' && row.route}
          {const route = $derived(row.route)}
          <span class="min-w-0">
            {@render title(row.hostname ?? '')}
            <span class="under">
              <Chip text="HTTPS" tone="HTTPS" />
              {@render mono(`:${route.port}`)}
              {#each route.scopes as s (s)}
                <Chip text={s === 'internal' ? 'Internal' : 'External'} />
              {/each}
            </span>
          </span>
          <span class="min-w-0">
            {@render title(e.name)}
            <span class="under">
              {@render arrow()}
              {@render mono(backend(route))}
            </span>
            {@render wrong(trouble(e, state, route.message), state)}
          </span>
        {:else if view === 'tcp' && row.route}
          {const route = $derived(row.route)}
          <span class="min-w-0">
            {@render title(`:${route.port}`, true)}
            <span class="under">
              <Chip text="TCP" tone="TCP" />
              {#if route.entryPoints.length}
                <span class="truncate font-mono" title={route.entryPoints.join(' · ')}>{route.entryPoints.join(' · ')}</span>
              {/if}
              {#each route.scopes as s (s)}
                <Chip text={s === 'internal' ? 'Internal' : 'External'} />
              {/each}
            </span>
          </span>
          <span class="min-w-0">
            {@render title(e.name)}
            <span class="under">
              {@render arrow()}
              {@render mono(backend(route))}
            </span>
            {@render wrong(trouble(e, state, route.message), state)}
          </span>
        {:else if row.record}
          {const record = $derived(row.record)}
          <span class="min-w-0">
            {@render title(record.name)}
            <span class="under">
              <Chip text={record.type} />
              <span class="truncate" title={e.name}>{e.name}</span>
            </span>
          </span>
          <span class="min-w-0">
            {@render title(record.provider)}
            <span class="under">
              {@render mono(`TTL ${record.ttl}s`)}
              <span class="text-border" aria-hidden="true">·</span>
              <span class="truncate font-mono" title={record.value}>{record.value}</span>
            </span>
            {@render wrong(record.state === 'ready' || record.state === 'disabled' ? '' : record.reason, record.state)}
          </span>
        {/if}
        {@render status(state)}
      </button>
    {/each}
    {#if listed.length === 0}
      <div class="px-4 py-10 text-center text-sm text-faint">
        {query.trim() ? 'No matching publications' : 'Nothing is published'}
      </div>
    {/if}
  </div>

  <div class="flex flex-wrap justify-between gap-1.5 border-t border-border bg-sunken px-4 py-2.5 text-xs text-faint">
    <span>{counted(view, listed.length)}</span>
    <span>Scope: {scope || '—'}</span>
  </div>
</section>
