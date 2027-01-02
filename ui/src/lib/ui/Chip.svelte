<script lang="ts">
  // A word in a small frame: a protocol in its color, or a plain word.
  let {
    text,
    tone = 'plain',
    title = '',
  }: { text: string; tone?: 'HTTPS' | 'TCP' | 'plain'; title?: string } = $props();

  const color = { HTTPS: 'bg-web/10 text-web', TCP: 'bg-tcp/10 text-tcp', plain: 'border border-border text-muted-foreground' };
</script>

<span class="inline-flex items-center rounded-chip px-1.5 py-px text-xs whitespace-nowrap {color[tone]}" title={title || undefined}>{text}</span>
