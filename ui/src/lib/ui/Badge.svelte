<script lang="ts">
  import type { Snippet } from 'svelte';

  type Tone = 'ready' | 'degraded' | 'pending' | 'off' | 'primary' | 'muted';

  let { tone = 'muted', title = '', children }: { tone?: Tone; title?: string; children: Snippet } = $props();

  const tones: Record<Tone, string> = {
    ready: 'bg-ready/10 text-ready',
    degraded: 'bg-degraded/10 text-degraded',
    pending: 'bg-pending/10 text-pending',
    off: 'bg-muted text-muted-foreground',
    primary: 'bg-primary/10 text-primary',
    muted: 'bg-muted text-muted-foreground',
  };
</script>

<span class="inline-flex h-5 items-center rounded-md px-2 text-xs font-medium whitespace-nowrap {tones[tone]}" title={title || undefined}>
  {@render children()}
</span>
