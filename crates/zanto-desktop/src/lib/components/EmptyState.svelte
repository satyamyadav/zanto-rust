<script lang="ts">
  import type { Component, Snippet } from "svelte";

  let { icon: Icon, text, children }: {
    icon: Component<{ class?: string }>;
    /** What this page is for, in one sentence. */
    text: string;
    /** One button to begin. */
    children?: Snippet;
  } = $props();
</script>

<div class="flex flex-col items-center gap-4 rounded-xl border border-dashed px-6 py-16 text-center">
  <div class="rounded-full bg-accent p-3 text-accent-foreground"><Icon class="size-6" /></div>
  <p class="max-w-md text-muted-foreground">{text}</p>
  {@render children?.()}
</div>
