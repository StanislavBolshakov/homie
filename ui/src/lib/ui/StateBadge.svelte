<script lang="ts">
  import { stateLabel, type State } from '../model';

  let { state }: { state: State } = $props();

  const dot: Record<State, string> = {
    ready: 'bg-ready',
    degraded: 'bg-degraded',
    pending: 'bg-pending',
    disabled: 'bg-off',
  };
  const pill: Record<State, string> = {
    ready: 'bg-ready/10 text-ready',
    degraded: 'bg-degraded/10 text-degraded',
    pending: 'bg-pending/10 text-pending',
    disabled: 'bg-muted text-muted-foreground',
  };
</script>

<span class="inline-flex h-6 items-center gap-2 rounded-full px-2 text-xs font-medium whitespace-nowrap {pill[state]}">
  <span class="size-1.5 rounded-full {dot[state]} {state === 'pending' ? 'animate-pulse' : ''}"></span>
  {stateLabel[state]}
</span>
