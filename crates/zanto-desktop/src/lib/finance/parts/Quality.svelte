<script lang="ts">
  import type { Account, Quality } from "$lib/ipc";
  import Attention from "./Attention.svelte";
  import { qualityTodos } from "./todos";
  import { usePlace } from "$lib/stores/nav.svelte";

  const nav = usePlace();
  /** Why the totals of this page may still change. */
  let { quality, accounts }: { quality: Quality; accounts: Account[] } = $props();
</script>

<Attention label="What may change these numbers" text={(n) => `${n} things may still change these numbers.`} todos={qualityTodos(nav, quality, accounts)} />
