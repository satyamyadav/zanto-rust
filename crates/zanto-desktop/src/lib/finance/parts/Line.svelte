<script lang="ts">
  import type { Snippet } from "svelte";
  import Info from "@lucide/svelte/icons/info";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";

  /** One thing the user should know or do, with its buttons at the end. */
  let { warn = false, children, actions }: { warn?: boolean; children: Snippet; actions?: Snippet } = $props();
  const Icon = $derived(warn ? TriangleAlert : Info);
</script>

<div
  class={[
    "flex flex-wrap items-center gap-x-3 gap-y-2 rounded-lg border px-3 py-2",
    warn ? "border-warning/40 bg-warning-soft/40" : "bg-card",
  ]}
>
  <Icon class={["size-4 shrink-0", warn ? "text-warning-soft-foreground" : "text-muted-foreground"]} />
  <div class="min-w-40 flex-1 break-words">{@render children()}</div>
  {#if actions}<div class="flex flex-wrap items-center gap-2">{@render actions()}</div>{/if}
</div>
