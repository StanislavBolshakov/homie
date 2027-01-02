<script lang="ts">
  import type { Snippet } from 'svelte';
  import { stateLabel, stateText, type State } from '../model';
  import { stateIcon } from '../icons';

  // `state`: a chip of the state with its icon and its name. Without it, an
  // outline around what it is given, in the color of `tone` when it has one.
  let {
    tone,
    state,
    title = '',
    children,
  }: { tone?: State; state?: State; title?: string; children?: Snippet } = $props();

  const tint: Record<State, string> = {
    ready: 'bg-primary/10 text-primary',
    degraded: 'bg-degraded/10 text-degraded',
    pending: 'bg-pending/10 text-pending',
    disabled: 'bg-faint/10 text-faint',
    unknown: 'bg-faint/10 text-faint',
  };
</script>

{#if state}
  {const Icon = $derived(stateIcon[state])}
  <span class="inline-flex items-center gap-1 rounded-[5px] px-[7px] py-1 text-[11px] whitespace-nowrap {tint[state]}" title={title || undefined}>
    <Icon size={12} strokeWidth={1.75} aria-hidden="true" />
    {stateLabel[state]}
  </span>
{:else}
  <span class="inline-flex h-5 items-center gap-1 rounded border border-border px-1.5 text-[11px] font-medium whitespace-nowrap {tone ? stateText[tone] : 'text-muted-foreground'}" title={title || undefined}>
    {@render children?.()}
  </span>
{/if}
