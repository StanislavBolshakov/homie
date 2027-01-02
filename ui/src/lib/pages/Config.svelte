<script lang="ts">
  import { store, readConfig } from '../api.svelte';
  import { grouped, read } from '../config';
  import Badge from '../ui/Badge.svelte';
  import Copy from '../ui/Copy.svelte';
  import Cpu from '@lucide/svelte/icons/cpu';
  import Network from '@lucide/svelte/icons/network';
  import Plug from '@lucide/svelte/icons/plug';
  import ShieldCheck from '@lucide/svelte/icons/shield-check';
  import Settings2 from '@lucide/svelte/icons/settings-2';
  import Braces from '@lucide/svelte/icons/braces';
  import type { Component } from 'svelte';
  import type { LucideProps } from '@lucide/svelte';

  type Icon = Component<LucideProps>;
  const ICON: Record<string, Icon> = {
    Controller: Cpu,
    Ingress: Network,
    'DNS providers': Plug,
    Readiness: ShieldCheck,
    UI: Settings2,
    Other: Braces,
  };

  // A value that says a secret is set, as the API writes it.
  const SECRET = ' (set)';

  const groups = $derived(grouped(store.config));

  $effect(() => {
    void readConfig();
  });
</script>

{#if store.configFailing}
  <p class="mb-4 rounded-control bg-degraded/10 px-3 py-2 text-sm text-degraded" role="status">
    The configuration could not be read: {store.config.length ? 'what is shown is from its last answer.' : 'nothing is shown.'}
  </p>
{/if}

{#if groups.length === 0 && !store.configFailing}
  <p class="py-10 text-center text-sm text-faint">No setting is shown.</p>
{:else}
  <div class="columns-1 gap-4 md:columns-2 2xl:columns-3">
    {#each groups as group (group.name)}
      {const Icon = $derived(ICON[group.name])}
      <section class="mb-4 break-inside-avoid min-w-0 overflow-hidden rounded-card border border-border bg-card" aria-label={group.name}>
        <header class="flex flex-wrap items-center gap-2 border-b border-border px-4 py-3">
          <span class="grid size-7 place-items-center rounded-control bg-muted text-muted-foreground"><Icon size={15} strokeWidth={1.75} /></span>
          <h2 class="text-sm font-semibold">{group.name}</h2>
          <span class="tnum ml-auto text-xs text-faint">{group.rows.length}</span>
        </header>
        {#if group.providers.length}
          <div class="flex flex-wrap items-center gap-1.5 border-b border-border bg-sunken px-4 py-2">
            {#each group.providers as provider (provider.name)}
              <span class="inline-flex items-center gap-1.5 text-xs" title={provider.detail || undefined}>
                <span class="text-muted-foreground">{provider.name}</span>
                {#if provider.on === undefined}
                  <Badge tone="unknown">Unknown</Badge>
                {:else if provider.on}
                  <Badge tone="ready">Enabled</Badge>
                {:else}
                  <Badge tone="disabled">Disabled</Badge>
                {/if}
              </span>
            {/each}
          </div>
        {/if}
        <dl class="divide-y divide-border">
          {#each group.rows as [key, raw] (key)}
            {const secret = $derived(raw.endsWith(SECRET))}
            <div class="flex items-center gap-3 px-4 py-2 hover:bg-muted">
              <dt class="w-[58%] min-w-0 shrink-0 truncate font-mono text-xs text-muted-foreground" title={key}>{key}</dt>
              <dd class="flex min-w-0 flex-1 items-center gap-0.5">
                {#if secret}
                  <span class="truncate font-mono text-xs text-faint" title={raw.slice(0, -SECRET.length)}>{raw.slice(0, -SECRET.length)}</span>
                  <span class="ml-1 rounded-chip border border-border px-1.5 py-px font-mono text-xs whitespace-nowrap text-faint">•••• set</span>
                {:else}
                  <span class="truncate font-mono text-xs" title={raw}>{read(raw)}</span>
                {/if}
                <Copy value={raw} label={key} />
              </dd>
            </div>
          {/each}
        </dl>
      </section>
    {/each}
  </div>
{/if}
