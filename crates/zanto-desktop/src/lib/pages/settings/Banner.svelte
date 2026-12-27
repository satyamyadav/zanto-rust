<script lang="ts">
  import type { Snippet } from "svelte";

  /** Something the user must know, with what can be done about it. */
  let { text, children }: { text: string; children?: Snippet } = $props();
</script>

<div
  role="alert"
  class="mb-6 flex flex-wrap items-center gap-x-4 gap-y-3 rounded-lg bg-warning-soft px-4 py-3 text-warning-soft-foreground"
>
  <p class="min-w-60 flex-1 break-words">{text}</p>
  <div class="flex gap-2 text-foreground">{@render children?.()}</div>
</div>
