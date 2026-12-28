<script lang="ts">
  import type { Snippet } from "svelte";
  import { usePlace } from "$lib/stores/nav.svelte";

  /** At the bottom of its place, below what scrolls: how far a job is and the button that finishes it, or the pages of a list. */
  let { label = "Next step", children }: { label?: string; children: Snippet } = $props();

  const chat = usePlace().id === "chat";
  const name = `${usePlace().id}-bar`;
  let height = $state(0);
  // The line with "Undo" stands above it.
  $effect(() => {
    const { style } = document.documentElement;
    style.setProperty(`--${name}`, `${height}px`);
    return () => style.removeProperty(`--${name}`);
  });
  /** To its place in the window. */
  function move(bar: HTMLElement) {
    document.getElementById(name)?.append(bar);
    return { destroy: () => bar.remove() };
  }
</script>

<!-- Stays where it is: Svelte looks for it there when the page goes. -->
<div hidden>
  <div use:move bind:offsetHeight={height} role="group" aria-label={label} class={["bg-background", !chat && "border-t"]}>
    <div class={["mx-auto flex max-w-[1120px] flex-wrap items-center gap-x-4 gap-y-2", chat ? "px-4 py-2" : "min-h-16 px-6 py-3"]}>{@render children()}</div>
  </div>
</div>
