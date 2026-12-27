<script lang="ts">
  import type { StartState } from "$lib/ipc";

  /** Above every page: what the user must know about the last start. */
  let { start }: { start: StartState } = $props();
</script>

{#if start.message}
  <p role="alert" class="mb-6 rounded-lg bg-warning-soft px-4 py-2 text-warning-soft-foreground">{start.message}</p>
{/if}
