<script lang="ts">
  import { clock, ago } from '../model';
  import { store } from '../api.svelte';
  import Badge from '../ui/Badge.svelte';
  import Card from '../ui/Card.svelte';
  import Segmented from '../ui/Segmented.svelte';
  import { go } from '../router.svelte';

  type Kind = 'all' | 'Warning' | 'Normal';
  let kind: Kind = $state('all');

  const segments: { value: Kind; label: string }[] = [
    { value: 'all', label: 'All' },
    { value: 'Warning', label: 'Warnings' },
    { value: 'Normal', label: 'Normal' },
  ];
  const shown = $derived(kind === 'all' ? store.events : store.events.filter((ev) => ev.type === kind));

  function link(object: string): string {
    const [namespace, name] = object.split('/');
    return `/exposures/${namespace}/${name}`;
  }
</script>

<div class="space-y-6">
  <div class="flex items-baseline gap-3">
    <h1 class="text-2xl font-semibold tracking-tight">Events</h1>
    <p class="tnum text-sm text-muted-foreground">last 200</p>
  </div>

  <Segmented bind:value={kind} options={segments} />

  <div class="hidden md:block">
  <Card flush>
    <div class="overflow-x-auto">
      <table class="w-full text-sm">
        <thead>
          <tr class="border-b border-border text-left text-xs text-muted-foreground">
            <th class="tnum px-5 py-3 font-medium">Time</th>
            <th class="px-5 py-3 font-medium">Type</th>
            <th class="px-5 py-3 font-medium">Reason</th>
            <th class="px-5 py-3 font-medium">Object</th>
            <th class="px-5 py-3 font-medium">Message</th>
          </tr>
        </thead>
        <tbody class="divide-y divide-border">
          {#each shown as ev (ev.id)}
            <tr class="transition-colors hover:bg-muted/60">
              <td class="tnum px-5 py-3 whitespace-nowrap text-muted-foreground" title={ago(ev.at)}>{clock(ev.at)}</td>
              <td class="px-5 py-3"><Badge tone={ev.type === 'Warning' ? 'degraded' : 'ready'}>{ev.type}</Badge></td>
              <td class="px-5 py-3 font-mono text-xs leading-6">{ev.reason}</td>
              <td class="px-5 py-3">
                <button class="font-mono text-xs leading-6 text-primary hover:underline" onclick={() => go(link(ev.object))}>{ev.object}</button>
              </td>
              <td class="px-5 py-3 text-muted-foreground">{ev.message}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  </Card>
  </div>

  <div class="md:hidden">
  <Card flush>
    <ul class="divide-y divide-border">
      {#each shown as ev (ev.id)}
        <li class="px-5 py-3">
          <div class="flex items-center gap-2 text-xs">
            <span class="grid w-4 shrink-0 place-items-center">
              <span class="size-1.5 rounded-full {ev.type === 'Warning' ? 'bg-degraded' : 'bg-ready'}"></span>
            </span>
            <span class="tnum text-muted-foreground">{clock(ev.at)}</span>
            <span class="truncate font-mono font-medium" title={ev.reason}>{ev.reason}</span>
            <button class="ml-auto truncate pl-4 font-mono text-muted-foreground" title={ev.object} onclick={() => go(link(ev.object))}>{ev.object}</button>
          </div>
          <p class="mt-1 pl-6 text-sm text-muted-foreground">{ev.message}</p>
        </li>
      {/each}
    </ul>
  </Card>
  </div>
</div>
