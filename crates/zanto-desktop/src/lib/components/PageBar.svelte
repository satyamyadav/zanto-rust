<script lang="ts">
  import type { Snippet } from "svelte";

  /** At the bottom of a page, always in view: how far a job is, and the button that finishes it. */
  let { children }: { children: Snippet } = $props();

  let height = $state(0);
  // The line with "Undo" stands above it.
  $effect(() => {
    const { style } = document.documentElement;
    style.setProperty("--page-bar", `${height}px`);
    return () => style.removeProperty("--page-bar");
  });
</script>

<div bind:offsetHeight={height} role="group" aria-label="Next step" class="sticky bottom-0 z-20 -mx-6 flex min-h-16 flex-wrap items-center gap-x-4 gap-y-2 border-t bg-background px-6 py-3">
  {@render children()}
</div>
