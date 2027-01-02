<script lang="ts">
  import { stateDot, stateLabel, type Exposure, type State } from './model';
  import { health, STATES } from './publication';

  let {
    exposures,
    stale,
    filter,
    onFilter,
  }: {
    exposures: Exposure[];
    stale: boolean;
    // The state the registry is filtered to, and what chooses it.
    filter?: State;
    onFilter: (state: State) => void;
  } = $props();

  const summary = $derived(health(exposures));
</script>

<div class="flex flex-col items-end gap-2 max-[650px]:w-full max-[650px]:items-start">
  <div
    class="flex items-center gap-[13px] pt-2.5 whitespace-nowrap max-[650px]:gap-[7px] max-[650px]:pt-1"
    title="{summary.ready} of {summary.total} Exposures ready{stale ? ', as of the last answer' : ''}"
  >
    {#if summary.segments.length}
      <div
        class="grid h-[30px] items-stretch gap-[3px] max-[650px]:h-[22px] max-[650px]:gap-[2px] max-[380px]:hidden"
        style="grid-template-columns: repeat({summary.segments.length}, 5px)"
        aria-hidden="true"
      >
        {#each summary.segments as state, i (i)}
          <span class="block rounded-[2px] {stateDot[state]} {i % 2 ? '' : 'opacity-80'}"></span>
        {/each}
      </div>
    {/if}
    <div>
      <strong class="block text-lg leading-[1.1] font-semibold tracking-[-0.4px] max-[650px]:text-base">{summary.ready} / {summary.total}</strong>
      <div class="mt-1 text-xs {stale ? 'text-degraded' : 'text-ready'}">
        {stale ? 'ready, stale' : 'Exposures ready'}
      </div>
    </div>
  </div>

  <div class="flex flex-wrap items-center gap-0.5" role="group" aria-label="Filter by state">
    {#each STATES as state (state)}
      <button
        class="flex items-center gap-1.5 rounded-chip px-1.5 py-1 text-xs transition-colors hover:bg-muted {filter === state
          ? 'bg-selected text-foreground'
          : summary.counts[state]
            ? 'text-muted-foreground'
            : 'text-faint'}"
        aria-pressed={filter === state}
        title="Show the {stateLabel[state]} Exposures alone"
        onclick={() => onFilter(state)}
      >
        <span class="block size-1.5 rounded-full {stateDot[state]}"></span>
        {stateLabel[state]}
        <span class="tnum font-medium">{summary.counts[state]}</span>
      </button>
    {/each}
  </div>
</div>
