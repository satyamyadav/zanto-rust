<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import { amount, day } from "$lib/format";
  import type { Account } from "$lib/ipc";
  import { tryAct } from "./act";
  import Line from "./Line.svelte";

  /** A checked statement says something else than the balance the user typed. */
  let { account: a, name = false, code }: { account: Account; name?: boolean; code: boolean } = $props();

  const show = (value: number) => amount(a.type === "credit" ? -value : value, a.currency, { code });
</script>

{#if a.question}
  {@const q = a.question}
  <Line warn>
    {name ? `${a.name}: ` : ""}{q.typed === null ? "" : `Your typed ${a.type === "credit" ? "debt" : "balance"} for ${day(q.date)} is ${show(q.typed)}. `}{q.file} says {show(q.statement)}{q.typed === null ? ` for ${day(q.date)}` : ""}.
    {#snippet actions()}
      <Button variant="outline" size="sm" onclick={() => tryAct("use_statement_balance", { accountId: a.id }, `${a.name} now uses the balance of the statement`)}>Use the statement</Button>
      <Button variant="ghost" size="sm" onclick={() => tryAct("dismiss", { kind: "balance", key: q.key }, `${a.name} keeps your balance`)}>Keep mine</Button>
    {/snippet}
  </Line>
{/if}
