<script lang="ts">
  import ErrorState from "$lib/components/ErrorState.svelte";
  import type { StartState } from "$lib/ipc";

  /** The data can't be opened. `onretry` starts again. */
  let { start, onretry }: { start: StartState; onretry: () => unknown } = $props();
</script>

<ErrorState text={start.message ?? "zanto can't open your data."} {onretry} />
