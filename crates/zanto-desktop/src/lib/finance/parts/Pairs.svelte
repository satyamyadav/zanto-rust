<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import type { Match } from "$lib/ipc";
  import { confirm } from "$lib/stores/confirm.svelte";
  import { MANY, tryAct } from "./act";
  import PaymentLine from "./PaymentLine.svelte";
  import { steady } from "./steady";
  import { some } from "./words";

  /** Payments that may belong together. Both sides count until the user decides. */
  let { matches, code }: { matches: Match[]; code: boolean } = $props();

  const PART = 20;
  let shown = $state(PART);
  let busy = $state(false);

  const TEXT = {
    near: { title: "Is this the same payment twice?", yes: "Same, count it once", no: "Different, keep both", done: "Counted once" },
    conflict: { title: "Same reference, but different amounts. Is it the same payment?", yes: "Same, keep the first", no: "Different, keep both", done: "Kept the first one" },
    transfer: { title: "Is this a transfer between your accounts?", yes: "Yes, a transfer", no: "No, count both", done: "Saved as a transfer" },
  };

  // Many near pairs between the same two files can be answered together.
  const groups = $derived.by(() => {
    const out = new Map<string, Match[]>();
    for (const m of matches) {
      const [a, b] = [m.first.statement, m.second.statement];
      if (m.reason === "near" && a && b) out.set(`${a.id}-${b.id}`, [...(out.get(`${a.id}-${b.id}`) ?? []), m]);
    }
    return [...out.values()].filter((list) => list.length > 1);
  });

  async function decide(list: Match[], yes: boolean, text: string) {
    if (list.length > MANY && !(await confirm({ title: `Count ${some(list.length, "pair")} once?`, action: `Count ${some(list.length, "pair")} once` }))) return;
    busy = true;
    await tryAct(yes ? "confirm_matches" : "reject_matches", { ids: list.map((m) => m.id) }, text);
    busy = false;
  }
</script>

<div use:steady class="space-y-3">
  {#each groups as list (list[0].id)}
    <div class="flex flex-wrap items-center gap-3 rounded-lg bg-muted px-3 py-2">
      <span class="min-w-40 flex-1 break-words">{some(list.length, "pair")} between {list[0].first.statement!.file} and {list[0].second.statement!.file}</span>
      <Button size="sm" variant="outline" disabled={busy} onclick={() => decide(list, true, `${some(list.length, "pair")} counted once`)}>All the same</Button>
    </div>
  {/each}
  {#each matches.slice(0, shown) as m (m.id)}
    {@const text = TEXT[m.reason]}
    <div role="group" aria-label={text.title} class="space-y-3 rounded-lg border p-3">
      <div class="font-medium">{text.title}</div>
      {#each [m.first, m.second] as side (side.id)}
        <div class="flex"><PaymentLine payment={side} {code} /></div>
      {/each}
      <div class="flex flex-wrap gap-2">
        <Button size="sm" variant="outline" disabled={busy} onclick={() => decide([m], true, text.done)}>{text.yes}</Button>
        <Button size="sm" variant="ghost" disabled={busy} onclick={() => decide([m], false, "Both are kept")}>{text.no}</Button>
      </div>
    </div>
  {/each}
  {#if matches.length > shown}<Button variant="ghost" onclick={() => (shown += PART)}>Show more ({matches.length - shown})</Button>{/if}
</div>
