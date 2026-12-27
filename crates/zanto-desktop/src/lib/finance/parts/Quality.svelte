<script lang="ts">
  import type { Quality } from "$lib/ipc";
  import Attention from "./Attention.svelte";
  import { qualityTodos } from "./todos";

  /** Why the totals of this page may still change. */
  let { quality }: { quality: Quality } = $props();
</script>

<Attention label="What may change these numbers" text={(n) => `${n} things may still change these numbers.`} todos={qualityTodos(quality)} />
