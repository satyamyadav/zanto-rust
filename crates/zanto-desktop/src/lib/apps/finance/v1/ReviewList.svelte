<script lang="ts">
  import { ipc } from "$lib/ipc";
  import { formatCurrency } from "../format";
  import { Button } from "$lib/components/ui/button";
  import type { Match, MatchSide } from "./statements";

  // Pairs the app is not sure about. Both entries count until the user decides.
  let { matches, waiting, onChange }: { matches: Match[]; waiting: number; onChange: () => void } = $props();

  let busy = $state(false);
  let error = $state<string | null>(null);

  // Likely duplicates between the same two statements can be confirmed together.
  const groups = $derived.by(() => {
    const out = new Map<string, Match[]>();
    for (const m of matches) {
      const [a, b] = [m.first.statement_id, m.second.statement_id];
      if (m.kind === "same" && m.reason === "near" && a !== null && b !== null) {
        const key = `${a}-${b}`;
        out.set(key, [...(out.get(key) ?? []), m]);
      }
    }
    return [...out].filter(([, list]) => list.length > 1);
  });

  async function decide(action: "confirm_matches" | "reject_matches", ids: number[]) {
    busy = true;
    error = null;
    try {
      await ipc.runAppAction("finance", action, { ids });
    } catch (e) {
      error = `${e}`;
    } finally {
      busy = false;
      onChange();
    }
  }

  const TEXT = {
    near: { title: "The same transaction twice?", yes: "Same, count once", no: "Different, keep both" },
    conflict: { title: "Same reference, different amounts", yes: "Same, keep the first", no: "Different, keep both" },
    transfer: { title: "A transfer between your accounts?", yes: "Yes, a transfer", no: "Not a transfer" },
  };
</script>

{#snippet side(s: MatchSide)}
  <div class="flex items-start justify-between gap-3">
    <div class="min-w-0">
      <div class="break-words">{s.description || "No description"}</div>
      <div class="break-words text-xs text-muted-foreground">{s.date} · {s.account} · {s.file ?? "typed by you"}</div>
    </div>
    <div class="whitespace-nowrap tabular-nums">{s.direction === "out" ? "−" : "+"}{formatCurrency(s.amount, s.currency)}</div>
  </div>
{/snippet}

<section class="space-y-3 rounded-lg border border-border bg-card p-4" aria-label="Needs review">
  <div>
    <div class="text-sm font-medium">Needs review ({waiting})</div>
    <p class="text-xs text-muted-foreground">Both entries of each pair count in your totals until you decide.</p>
  </div>
  {#if error}<div role="alert" class="text-sm text-destructive">{error}</div>{/if}

  {#each groups as [key, list] (key)}
    <div class="flex items-center justify-between gap-3 rounded-md bg-muted/40 px-3 py-2 text-sm">
      <span class="min-w-0 break-words">{list.length} pairs between {list[0].first.file} and {list[0].second.file}</span>
      <Button size="sm" variant="outline" disabled={busy} onclick={() => decide("confirm_matches", list.map((m) => m.id))}>
        All the same
      </Button>
    </div>
  {/each}

  {#each matches as m (m.id)}
    {@const text = TEXT[m.reason]}
    <div class="space-y-2 rounded-md border border-border p-3 text-sm" role="group" aria-label={text.title}>
      <div class="text-xs font-medium text-muted-foreground">{text.title}</div>
      {@render side(m.first)}
      {@render side(m.second)}
      <div class="flex flex-wrap gap-2">
        <Button size="sm" disabled={busy} onclick={() => decide("confirm_matches", [m.id])}>{text.yes}</Button>
        <Button size="sm" variant="ghost" disabled={busy} onclick={() => decide("reject_matches", [m.id])}>{text.no}</Button>
      </div>
    </div>
  {/each}
  {#if waiting > matches.length}
    <p class="text-xs text-muted-foreground">Showing the first {matches.length}.</p>
  {/if}
</section>
