<script lang="ts">
  import type { Snippet } from "svelte";
  import type { BlockData } from "$lib/ipc";
  import { assistant } from "$lib/stores/assistant.svelte";
  import { amount, day, month } from "$lib/format";
  import { cleanPage } from "./page";
  import { appTable, chartTable, empty, type Shown } from "./shape";
  import Chart from "./Chart.svelte";
  import Drawn from "./Drawn.svelte";
  import Table from "./Table.svelte";

  let { card, title, asTable = false, markdown }: {
    card: Shown;
    title: string;
    /** A chart as its table. */
    asTable?: boolean;
    /** How Markdown is drawn. Without it, the text as it is. */
    markdown?: Snippet<[string]>;
  } = $props();
  const data = $derived(card.data);
  /** For "Hide amounts": the cards of zanto hold real ones. */
  /** As amounts are written, with the decimals of the currency; "•••" while they are hidden. */
  const money = (t: BlockData["table"], currency: (row: BlockData["table"]["rows"][number]) => string) => {
    const write = (value: string | number | null, row: (typeof t.rows)[number]) =>
      assistant.hideAmounts ? "•••" : typeof value === "number" ? amount(value, currency(row)) : value;
    return { ...t, rows: t.rows.map((r) => ({ ...r, amount: write(r.amount, r), before: write(r.before, r) })) };
  };
</script>

{#if empty(card)}
  <p class="text-muted-foreground">No rows</p>
{:else if data?.report && (card.kind === "table" || card.kind === "chart" || card.kind === "metric")}
  <Drawn {card} {title} {asTable} />
{:else if card.kind === "text"}
  {#if markdown}{@render markdown(data)}{:else}<div class="whitespace-pre-wrap break-words">{data}</div>{/if}
{:else if card.kind === "html"}
  <iframe {title} sandbox="" referrerpolicy="no-referrer" srcdoc={cleanPage(data)} class="h-96 w-full rounded-lg border bg-white"></iframe>
{:else if card.kind === "table"}
  <Table {data} label={title} />
{:else if card.kind === "chart"}
  {#if asTable}<Table data={chartTable(data)} label={title} />{:else}<Chart {data} label={title} />{/if}
{:else if card.kind === "metric"}
  <dl class="grid grid-cols-[repeat(auto-fill,minmax(9rem,1fr))] gap-3">
    {#each data.items as item, i (i)}
      <div class="rounded-lg bg-muted p-3">
        <dt class="text-xs text-muted-foreground">{item.label}</dt>
        <dd class="text-xl font-semibold break-words tabular-nums">{item.value}</dd>
        {#if item.note}<dd class="text-xs text-muted-foreground">{item.note}</dd>{/if}
      </div>
    {/each}
  </dl>
{:else if card.kind === "facts"}
  <dl class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
    {#each data.items as item, i (i)}<dt class="text-muted-foreground">{item.label}</dt><dd class="break-words">{item.value}</dd>{/each}
  </dl>
{:else if card.kind === "list"}
  <ul class="list-disc space-y-1 pl-5">{#each data.items as item, i (i)}<li class="break-words">{item}</li>{/each}</ul>
{:else if card.kind === "month_summary"}
  <p class="mb-2 text-muted-foreground">{month(data.month)}: left over {assistant.hideAmounts ? "•••" : amount(data.net, data.currency, { code: true })}</p>
  <Table data={money(appTable(card), () => data.currency)} label={title} />
{:else if card.kind === "transactions"}
  <Table data={money(appTable({ kind: card.kind, data: { ...data, rows: data.rows.map((t: { date: string }) => ({ ...t, date: day(t.date) })) } }), (r) => String(r.currency))} label={title} />
  {#if data.total > data.rows.length}<p class="mt-2 text-xs text-muted-foreground">The first {data.rows.length} of {data.total}</p>{/if}
{:else if card.kind === "change"}
  <p>{data.text}</p>
{:else}
  <pre class="max-h-96 overflow-auto text-xs">{JSON.stringify(data, null, 2)}</pre>
{/if}
