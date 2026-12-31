<script lang="ts">
  import { store } from '../api.svelte';
  import Badge from '../ui/Badge.svelte';
  import Card from '../ui/Card.svelte';

  const secret = /\(set\)/;

  function setting(key: string): string | undefined {
    return store.config.find(([k]) => k === key)?.[1];
  }

  // A number of seconds, as it reads best.
  function span(seconds: string | undefined): string {
    const n = Number(seconds);
    if (!seconds || !Number.isFinite(n)) return seconds ?? '';
    return n >= 60 && n % 60 === 0 ? `${n / 60} min` : `${n} s`;
  }

  const shown = $derived([
    { label: 'CoreDNS', on: setting('coredns.server') !== undefined, value: setting('coredns.zones') },
    { label: 'MikroTik', on: setting('mikrotik.url') !== undefined, value: '' },
    { label: 'Active check', on: setting('readiness.resolver') !== undefined, value: span(setting('readiness.schedule.interval')) },
    { label: 'Identity', value: setting('clusterId') ?? '', mono: true },
  ]);
</script>

<div class="space-y-6">
  <h1 class="text-2xl font-semibold tracking-tight">Configuration</h1>

  <div
    class="grid grid-cols-2 gap-4 lg:grid-cols-4 lg:divide-x lg:divide-border lg:overflow-hidden lg:rounded-xl lg:border lg:border-border lg:bg-card lg:shadow-xs dark:lg:shadow-none"
  >
    {#each shown as fact (fact.label)}
      <div class="min-w-0 rounded-xl border border-border bg-card px-4 py-4 lg:rounded-none lg:border-0 lg:px-5 lg:py-5">
        <div class="text-xs font-medium tracking-wider text-muted-foreground uppercase">{fact.label}</div>
        <div class="mt-3 flex items-center gap-2">
          {#if fact.on !== undefined}
            <Badge tone={fact.on ? 'ready' : 'off'}>{fact.on ? 'on' : 'off'}</Badge>
          {/if}
          {#if fact.value}
            <span class="truncate text-sm {fact.mono ? 'font-mono' : ''}">{fact.value}</span>
          {/if}
        </div>
      </div>
    {/each}
  </div>

  <Card flush>
    <dl class="divide-y divide-border">
      {#each store.config as [key, value] (key)}
        <div class="flex flex-col gap-1 px-5 py-3 md:flex-row md:items-center md:justify-between md:gap-6">
          <dt class="font-mono text-xs leading-6 text-muted-foreground">{key}</dt>
          <dd class="min-w-0 md:text-right">
            {#if secret.test(value)}
              <span class="inline-flex flex-wrap items-center gap-2">
                <Badge>{value.replace(secret, '')}</Badge>
                <span class="font-mono text-xs text-muted-foreground">•••••• set</span>
              </span>
            {:else}
              <span class="font-mono text-xs leading-6 break-all">{value}</span>
            {/if}
          </dd>
        </div>
      {/each}
    </dl>
  </Card>
</div>
