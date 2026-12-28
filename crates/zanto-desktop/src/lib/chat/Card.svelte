<script lang="ts">
  // A card from the data of the answer. Package 3c replaces the placeholder for charts and pages.
  import { Button } from "$lib/components/ui/button";
  import { undo } from "$lib/finance/parts/act";
  import { amount, day, month } from "$lib/format";
  import type { Block } from "$lib/ipc";
  import { assistant } from "$lib/stores/assistant.svelte";
  import { nav, type FinancePage } from "$lib/stores/nav.svelte";
  import { say } from "$lib/stores/toast.svelte";
  import Markdown from "./Markdown.svelte";

  let { block, chatId }: { block: Block; chatId: string } = $props();

  const money = (value: number, currency: string, plus = false) => (assistant.hideAmounts ? "•••" : amount(value, currency, { plus }));
  const page = $derived.by((): FinancePage | null => {
    if (block.kind === "transactions") return { kind: "transactions", filter: block.data.filter };
    if (block.kind === "month_summary") return { kind: "overview", month: block.data.month };
    return null;
  });
  let undone = $state(false);
  async function takeBack(id: number) {
    try {
      if (await undo([id])) {
        undone = true;
        say("Undone");
      }
    } catch (e) {
      say(String(e));
    }
  }
</script>

{#if block.kind === "change"}
  <div class="flex items-center gap-3 rounded-lg border bg-card px-4 py-2">
    <span class={["flex-1 break-words", undone && "text-muted-foreground line-through"]}>{block.data.text}</span>
    {#if undone}<span class="text-muted-foreground">Undone</span>
    {:else}<Button variant="outline" size="sm" onclick={() => block.kind === "change" && takeBack(block.data.operationId)}>Undo</Button>{/if}
  </div>
{:else}
  <section aria-label={block.title} class="min-w-0 rounded-xl border bg-card p-4">
    <div class="mb-2 flex min-h-7 items-center justify-between gap-3">
      <h3 class="font-semibold">{block.title}</h3>
      {#if page}<Button variant="outline" size="sm" onclick={() => nav.openSide(chatId, page)}>Open</Button>{/if}
    </div>
    <div class="overflow-x-auto">
      {#if block.kind === "table"}
        <table class="w-full border-collapse">
          <thead>
            <tr class="border-b">{#each block.data.columns as c}<th class={["px-2 py-1 font-medium", c.align === "right" ? "text-right" : "text-left"]}>{c.label}</th>{/each}</tr>
          </thead>
          <tbody>
            {#each block.data.rows as row}
              <tr class="border-b last:border-0">
                {#each block.data.columns as c}<td class={["px-2 py-1", c.align === "right" && "text-right tabular-nums"]}>{row[c.key] ?? ""}</td>{/each}
              </tr>
            {/each}
          </tbody>
        </table>
      {:else if block.kind === "list"}
        <ul class="list-disc space-y-1 pl-5">{#each block.data.items as item}<li>{item}</li>{/each}</ul>
      {:else if block.kind === "facts" || block.kind === "metric"}
        <dl class="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1">
          {#each block.data.items as item}
            <dt class="text-muted-foreground">{item.label}</dt>
            <dd class="tabular-nums">{item.value}{#if "note" in item && item.note}<span class="ml-2 text-muted-foreground">{item.note}</span>{/if}</dd>
          {/each}
        </dl>
      {:else if block.kind === "text"}
        <Markdown text={block.data} />
      {:else if block.kind === "month_summary"}
        {@const d = block.data}
        <p class="text-muted-foreground">{month(d.month)}</p>
        <dl class="my-2 flex flex-wrap gap-6">
          {#each [["Income", d.income], ["Spent", d.spent], ["Left", d.net]] as const as [label, value]}
            <div><dt class="text-muted-foreground">{label}</dt><dd class="font-display text-lg tabular-nums">{money(value, d.currency)}</dd></div>
          {/each}
        </dl>
        <table class="w-full border-collapse">
          <tbody>
            {#each d.categories as c}
              <tr class="border-t"><td class="py-1">{c.name}</td><td class="py-1 text-right tabular-nums">{money(c.amount, d.currency)}</td></tr>
            {/each}
          </tbody>
        </table>
      {:else if block.kind === "transactions"}
        {@const d = block.data}
        <table class="w-full border-collapse">
          <tbody>
            {#each d.rows as t (t.id)}
              <tr class="border-b last:border-0">
                <td class="py-1 pr-3 whitespace-nowrap text-muted-foreground">{day(t.date)}</td>
                <td class="w-full py-1 break-words">{t.name}</td>
                <td class="py-1 pl-3 text-right whitespace-nowrap tabular-nums">{money(t.direction === "in" ? t.amount : -t.amount, t.currency, true)}</td>
              </tr>
            {/each}
          </tbody>
        </table>
        {#if d.total > d.rows.length}<p class="mt-2 text-muted-foreground">{d.rows.length} of {d.total} payments. "Open" shows all.</p>{/if}
      {:else}
        <p class="rounded-lg bg-muted px-3 py-6 text-center text-muted-foreground">{block.kind === "chart" ? "Charts" : "Pages"} can't be shown yet.</p>
      {/if}
    </div>
    {#if block.asOf}<p class="mt-2 text-xs text-muted-foreground">As of {day(block.asOf)}</p>{/if}
  </section>
{/if}
