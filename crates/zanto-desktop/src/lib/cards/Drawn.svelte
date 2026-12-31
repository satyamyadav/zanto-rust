<script lang="ts">
  // A block that zanto drew with `report` (spec 12, "The block").
  import { Button } from "$lib/components/ui/button";
  import { sentence, some } from "$lib/finance/parts/words";
  import type { BlockData, Drawn } from "$lib/ipc";
  import Flat from "./Flat.svelte";
  import { money } from "./money";
  import { chartTable, type Shown } from "./shape";
  import Table from "./Table.svelte";
  import Upright from "./Upright.svelte";

  let { card, title, asTable = false }: { card: Shown; title: string; asTable?: boolean } = $props();

  const data = $derived(card.data as Drawn);
  const currency = $derived(data.currency ?? "");
  /** A column of a table, or the label of a number, without "(EUR)". */
  const full = (name: string) => data.full?.[name] ?? name;

  const budgets = $derived(card.kind === "table" && data.report?.show === "budgets");
  const table = $derived.by(() => {
    if (card.kind === "metric") return null;
    if (card.kind === "chart" && !asTable) return null;
    const t = card.kind === "chart" ? chartTable(card.data) : (card.data as BlockData["table"]);
    const rows: BlockData["table"]["rows"] = t.rows.map((row) => ({
      ...row,
      ...Object.fromEntries(t.columns.filter((c) => c.money).map((c) => [c.key, money(row[c.key], String(c.currency ?? row.currency ?? currency))])),
    }));
    if (!budgets) return { ...t, rows };
    // "Left" and "Over" in one column, and the currency once above: it fits a narrow card.
    const head = (c: (typeof t.columns)[number]) => ({ ...c, label: c.label.replace(` (${currency})`, "") });
    return {
      columns: [...t.columns.filter((c) => c.key !== "left" && c.key !== "over").map(head), { key: "rest", label: "Left or over", align: "right" as const }],
      rows: rows.map((r): (typeof rows)[number] => ({ ...r, rest: r.over ? `${r.over} over` : `${r.left} left` })),
    };
  });

  /** "Not exact: …" stands at its total. A table says it in the row of the total; elsewhere it
   * is a note. */
  const atRow = $derived(new Set(table?.rows.map((r) => r.note).filter(Boolean)));
  const atNumber = $derived(card.kind === "metric" ? (data.notes ?? []).filter((n) => n.startsWith("Not exact:")) : []);
  const also = $derived.by(() => {
    if (!data.also?.length) return "";
    const verb = data.report?.show === "income" ? "received" : "spent";
    const where = card.kind === "metric" ? "number" : card.kind === "table" ? "table" : "chart";
    const sums = data.also.map((a) => money(a.amount, a.currency, { code: true }));
    return `Also ${sums.join(" and ")} ${verb}, not in this ${where}.`;
  });
  /** "Show as table" of a chart that has too many rows for one. */
  const unshown = $derived(card.kind === "chart" && asTable ? data.all?.note : undefined);
  const notes = $derived([...(data.notes ?? []).filter((n) => !atRow.has(n) && !atNumber.includes(n)), ...(also ? [also] : []), ...(unshown ? [unshown] : [])]);

  let doubts = $state(false);
  const list = $derived(data.doubts ?? []);
</script>

{#if notes.length || list.length}
  <div class="mb-3 space-y-1 text-sm text-muted-foreground">
    {#each notes as note, i (i)}<p class="break-words">{note}</p>{/each}
    {#if list.length}
      <Button variant="link" size="sm" class="h-auto p-0 text-left whitespace-normal text-warning-soft-foreground" aria-expanded={doubts} onclick={() => (doubts = !doubts)}>
        {some(list.length, "thing")} may still change these numbers
      </Button>
      {#if doubts}
        <ul class="list-disc space-y-1 pl-5">{#each list as doubt, i (i)}<li class="break-words">{sentence(doubt)}</li>{/each}</ul>
      {/if}
    {/if}
  </div>
{/if}

{#if table}
  {#if budgets}<p class="mb-1 text-xs text-muted-foreground">Amounts in {currency}</p>{/if}
  <Table data={table} label={title} {full} />
{:else if card.kind === "metric"}
  <dl class="grid grid-cols-[repeat(auto-fill,minmax(9rem,1fr))] gap-3">
    {#each (card.data as BlockData["metric"]).items as item, i (i)}
      <div class="rounded-lg bg-muted p-3">
        <dt class="text-xs text-muted-foreground">{item.label}</dt>
        <dd class="text-xl font-semibold break-words tabular-nums">{money(item.value, currency)}</dd>
      </div>
    {/each}
  </dl>
  {#each atNumber as note, i (i)}<p class="mt-2 text-xs text-muted-foreground">{note}</p>{/each}
{:else if card.kind === "chart"}
  {@const chart = card.data as BlockData["chart"]}
  {#if chart.flat}<Flat data={chart} label={title} />{:else}<Upright data={chart} label={title} />{/if}
{/if}
