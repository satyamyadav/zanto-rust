<script lang="ts">
  import type { Snippet } from "svelte";

  /** `children`: grey shapes like the final layout. */
  let { children }: { children?: Snippet } = $props();
</script>

<!-- Nothing for 200 ms: most answers are faster. -->
<div role="status" aria-label="Loading" class="late">
  {#if children}
    {@render children()}
  {:else}
    <div class="space-y-3">
      {#each ["w-1/3", "w-full", "w-full", "w-2/3"] as width}
        <div class="h-5 animate-pulse rounded-md bg-muted {width}"></div>
      {/each}
    </div>
  {/if}
</div>

<style>
  .late {
    animation: show 0s 200ms both;
  }
  @keyframes show {
    from {
      visibility: hidden;
    }
  }
</style>
