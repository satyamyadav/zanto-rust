<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import type { Match } from "$lib/ipc";
  import { confirm } from "$lib/stores/confirm.svelte";
  import { MANY, tryAct } from "./act";
  import PaymentLine from "./PaymentLine.svelte";
  import { steady } from "./steady";
  import { some } from "./words";

  /** Payments that may belong together. Both sides count until the user decides. */
  let { matches, code, deposits }: { matches: Match[]; code: boolean; deposits: string[] } = $props();

  const PART = 20;
  let shown = $state(PART);
  let busy = $state(false);

  const TEXT = {
    near: { title: "Is this the same payment twice?", yes: "Same, count it once", no: "Different, keep both", done: "Counted once" },
    conflict: { title: "Same reference, but different amounts. Is it the same payment?", yes: "Same, keep the first", no: "Different, keep both", done: "Kept the first one" },
    transfer: { title: "Is this a transfer between your accounts?", yes: "Yes, a transfer", no: "No, count both", done: "Saved as a transfer" },
  };
  /** About a payment the user typed: it is `first`. */
  const TYPED = {
    statement: "Is this the same payment? The statement has it differently.",
    missing: "You typed this, but your statement doesn't have it.",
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

  async function decide(list: Match[], action: "confirm_matches" | "reject_matches" | "remove_typed", text: string) {
    if (list.length > MANY && !(await confirm({ title: `Count ${some(list.length, "pair")} once?`, action: `Count ${some(list.length, "pair")} once` }))) return;
    busy = true;
    await tryAct(action, { ids: list.map((m) => m.id) }, text);
    busy = false;
  }
</script>

<div use:steady class="space-y-3">
  {#each groups as list (list[0].id)}
    <div class="flex flex-wrap items-center gap-3 rounded-lg bg-muted px-3 py-2">
      <span class="min-w-40 flex-1 break-words">{some(list.length, "pair")} between {list[0].first.statement!.file} and {list[0].second.statement!.file}</span>
      <Button size="sm" variant="outline" disabled={busy} onclick={() => decide(list, "confirm_matches", `${some(list.length, "pair")} counted once`)}>All the same</Button>
    </div>
  {/each}
  {#snippet button(m: Match, name: string, action: Parameters<typeof decide>[1], done: string, variant: "outline" | "ghost" = "outline")}
    <Button size="sm" {variant} disabled={busy} onclick={() => decide([m], action, done)}>{name}</Button>
  {/snippet}
  {#each matches.slice(0, shown) as m (m.id)}
    {#if m.reason === "statement" || m.reason === "missing"}
      {@const removed = m.otherTyped ? "Removed both sides of the transfer" : "Removed the typed payment"}
      <div role="group" aria-label="{TYPED[m.reason]} {m.first.name}" class="space-y-3 rounded-lg border p-3">
        <div class="font-medium">{TYPED[m.reason]}</div>
        <div class="flex"><PaymentLine payment={m.first} {code} label="You typed" other={m.reason === "statement" ? m.second : undefined} /></div>
        {#if m.reason === "statement"}
          <div class="flex"><PaymentLine payment={m.second} {code} label="Statement" other={m.first} /></div>
        {/if}
        {#if m.first.transfer}
          {@const there = m.first.transfer.otherAccount}
          {@const out = m.first.direction === "out"}
          <p class="text-xs text-muted-foreground">
            A transfer {out ? "to" : "from"} {there}. If you remove the typed one, {deposits.includes(there) ? `its line on ${there} goes too`
              : m.otherTyped ? `its other side in ${there} goes too`
              : `the other side stays and counts as money ${out ? "in" : "out"}`}.
          </p>
        {/if}
        <div class="flex flex-wrap gap-2">
          {#if m.reason === "statement"}
            {@render button(m, "Same payment", "confirm_matches", "Counted once")}
            {@render button(m, "Remove the typed one", "remove_typed", removed)}
            {@render button(m, "Both are right", "reject_matches", "Both are kept", "ghost")}
          {:else}
            {@render button(m, "Remove the typed one", "remove_typed", removed)}
            {@render button(m, "Keep it", "reject_matches", "Kept. zanto won't ask about it again.", "ghost")}
          {/if}
        </div>
      </div>
    {:else}
      {@const text = TEXT[m.reason]}
      <div role="group" aria-label={text.title} class="space-y-3 rounded-lg border p-3">
        <div class="font-medium">{text.title}</div>
        {#each [m.first, m.second] as side (side.id)}
          <div class="flex"><PaymentLine payment={side} {code} /></div>
        {/each}
        <div class="flex flex-wrap gap-2">
          {@render button(m, text.yes, "confirm_matches", text.done)}
          {@render button(m, text.no, "reject_matches", "Both are kept", "ghost")}
        </div>
      </div>
    {/if}
  {/each}
  {#if matches.length > shown}<Button variant="ghost" onclick={() => (shown += PART)}>Show more ({matches.length - shown})</Button>{/if}
</div>
