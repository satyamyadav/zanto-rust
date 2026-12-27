<script lang="ts">
  import type { Snippet } from "svelte";

  /** One box with rows. */
  let { title, children }: { title?: string; children: Snippet } = $props();
</script>

<section class="space-y-2">
  {#if title}<h2 class="text-base font-semibold">{title}</h2>{/if}
  <div class="divide-y rounded-xl border bg-card">{@render children()}</div>
</section>
