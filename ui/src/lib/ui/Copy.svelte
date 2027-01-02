<script lang="ts">
  import Check from '@lucide/svelte/icons/check';
  import Copy from '@lucide/svelte/icons/copy';

  let { value, label = '' }: { value: string; label?: string } = $props();

  let done = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;

  // Puts the value on the clipboard: by the API of the clipboard where the
  // page is secure, by a selection elsewhere; says so for a moment.
  async function copy() {
    try {
      if (navigator.clipboard) {
        await navigator.clipboard.writeText(value);
      } else {
        const field = document.createElement('textarea');
        field.value = value;
        field.setAttribute('readonly', '');
        field.className = 'fixed top-0 -left-full opacity-0';
        document.body.append(field);
        field.select();
        document.execCommand('copy');
        field.remove();
      }
      done = true;
      clearTimeout(timer);
      timer = setTimeout(() => (done = false), 1200);
    } catch {
      done = false;
    }
  }
</script>

<button
  type="button"
  class="grid size-6 shrink-0 place-items-center rounded-chip text-faint transition-colors hover:bg-muted hover:text-foreground"
  title={done ? 'Copied' : `Copy ${label || 'the value'}`}
  aria-label={done ? 'Copied' : `Copy ${label || 'the value'}`}
  onclick={copy}
>
  {#if done}
    <Check size={13} strokeWidth={1.75} class="text-ready" />
  {:else}
    <Copy size={13} strokeWidth={1.75} />
  {/if}
</button>
