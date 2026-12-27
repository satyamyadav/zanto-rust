<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import { day } from "$lib/format";
  import type { Quality } from "$lib/ipc";
  import { nav } from "$lib/stores/nav.svelte";
  import { tryAct } from "./act";
  import { importFor } from "./files.svelte";
  import Line from "./Line.svelte";
  import { steady } from "./steady";
  import { some } from "./words";

  /** Why the totals of this page may still change. */
  let { quality: q }: { quality: Quality } = $props();

  const notes = $derived([
    ...(q.matchesWaiting ? [`${some(q.matchesWaiting, "pair")} to decide`] : []),
    ...(q.heldStatements ? [`${some(q.heldStatements, "statement")} not counted`] : []),
    ...(q.uncheckedStatements ? [`${some(q.uncheckedStatements, "statement")} not checked`] : []),
  ]);
</script>

{#if notes.length || q.gaps.length}
  <div use:steady role="group" aria-label="Why these numbers may still change" class="space-y-2">
    {#if notes.length}
      <Line warn>
        <span class="flex flex-wrap gap-x-3">
          These numbers may still change:
          {#each notes as note (note)}
            <button type="button" class="rounded-sm text-left underline underline-offset-2 outline-none focus-visible:ring-2 focus-visible:ring-ring" onclick={() => nav.go({ kind: "import" })}>{note}</button>
          {/each}
        </span>
      </Line>
    {/if}
    {#each q.gaps as gap (gap.key)}
      <Line warn>
        {gap.account}: a statement may be missing between {day(gap.from)} and {day(gap.to)}.
        {#snippet actions()}
          <Button variant="outline" size="sm" onclick={() => importFor(gap.accountId)}>Import it</Button>
          <Button variant="ghost" size="sm" onclick={() => tryAct("dismiss", { kind: "gap", key: gap.key }, "This gap no longer warns")}>I know</Button>
        {/snippet}
      </Line>
    {/each}
  </div>
{/if}
