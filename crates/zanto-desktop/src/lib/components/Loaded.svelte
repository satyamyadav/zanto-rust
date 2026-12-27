<script lang="ts" generics="T">
  import type { Snippet } from "svelte";
  import ErrorState from "./ErrorState.svelte";
  import Loading from "./Loading.svelte";

  /** Shows what `live()` gives. An error never hides content that is already there. */
  let { from, loading, children }: {
    from: { data: T | undefined; error: string | null; reload: () => unknown };
    loading?: Snippet;
    children: Snippet<[T]>;
  } = $props();
</script>

{#if from.error}<ErrorState text={from.error} line={from.data !== undefined} onretry={from.reload} />{/if}
{#if from.data !== undefined}
  {@render children(from.data)}
{:else if !from.error}
  <Loading children={loading} />
{/if}
