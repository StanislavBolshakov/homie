<script lang="ts" generics="T extends string">
  type Option = { value: T; label: string; count?: number };

  let { value = $bindable(), options }: { value?: T; options: Option[] } = $props();
</script>

<div class="max-w-full overflow-x-auto max-sm:[mask-image:linear-gradient(to_right,black_calc(100%-24px),transparent)]">
  <div class="inline-flex h-9 items-center rounded-lg bg-muted p-1 dark:bg-card">
    {#each options as option (option.value)}
      <button
        class="flex h-7 items-center gap-2 rounded-md px-3 text-sm whitespace-nowrap transition-colors {value === option.value ? 'bg-card font-medium text-foreground shadow-xs dark:bg-muted dark:shadow-none' : 'text-muted-foreground hover:text-foreground'}"
        onclick={() => (value = option.value)}
      >
        {option.label}
        {#if option.count !== undefined}
          <span class="tnum text-xs text-muted-foreground">{option.count}</span>
        {/if}
      </button>
    {/each}
  </div>
</div>
