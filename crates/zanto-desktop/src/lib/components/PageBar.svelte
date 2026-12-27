<script lang="ts">
  import type { Snippet } from "svelte";

  /** At the bottom of the window, below what scrolls: how far a job is and the button that finishes it, or the pages of a list. */
  let { label = "Next step", children }: { label?: string; children: Snippet } = $props();

  let height = $state(0);
  // The line with "Undo" stands above it.
  $effect(() => {
    const { style } = document.documentElement;
    style.setProperty("--page-bar", `${height}px`);
    return () => style.removeProperty("--page-bar");
  });
  /** To its place in the window. */
  function move(bar: HTMLElement) {
    document.getElementById("page-bar")?.append(bar);
    return { destroy: () => bar.remove() };
  }
</script>

<!-- Stays where it is: Svelte looks for it there when the page goes. -->
<div hidden>
  <div use:move bind:offsetHeight={height} role="group" aria-label={label} class="border-t bg-background">
    <div class="mx-auto flex min-h-16 max-w-[1120px] flex-wrap items-center gap-x-4 gap-y-2 px-6 py-3">{@render children()}</div>
  </div>
</div>
