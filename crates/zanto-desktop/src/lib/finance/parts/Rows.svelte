<script lang="ts">
  /** Grey shapes for a list that is loading. */
  let { count = 6, height = "h-10" }: { count?: number; height?: string } = $props();
</script>

<div class="space-y-3">
  {#each { length: count } as _}<div class="{height} animate-pulse rounded-lg bg-muted"></div>{/each}
</div>
