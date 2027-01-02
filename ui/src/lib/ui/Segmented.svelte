<script lang="ts" generics="T extends string">
  type Option = { value: T; label: string; count?: number };

  let {
    value,
    options,
    onSelect,
  }: { value: T; options: Option[]; onSelect: (value: T) => void } = $props();
</script>

<div class="inline-flex max-w-full flex-wrap items-center gap-1 overflow-x-auto rounded-control border border-border bg-card p-1" role="group">
  {#each options as option (option.value)}
    <button
      class="flex items-center gap-1.5 rounded-chip px-3 py-1.5 text-sm whitespace-nowrap transition-colors {value === option.value ? 'bg-accent font-semibold text-accent-foreground' : 'text-muted-foreground hover:text-foreground'}"
      aria-pressed={value === option.value}
      onclick={() => onSelect(option.value)}
    >
      {option.label}
      {#if option.count !== undefined}
        <span class="tnum opacity-70">{option.count}</span>
      {/if}
    </button>
  {/each}
</div>
