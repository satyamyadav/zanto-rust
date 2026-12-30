<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import { month as monthName } from "$lib/format";
  import type { Overview } from "$lib/ipc";
  import Block from "./Block.svelte";

  /** Income and spending of some months, side by side. */
  let { months, month, opened, before, running, show, onpick, onrows }: {
    months: Overview["byMonth"];
    /** The one that is open. */
    month: string;
    /** Its numbers: it need not be among `months`. */
    opened: { income: number; spent: number };
    /** The month before it, if there is one to compare with. */
    before: Overview["before"];
    /** This month isn't over yet. */
    running: boolean;
    /** An amount as text. */
    show: (value: number) => string;
    onpick: (month: string) => void;
    onrows: (month: string, counts: "income" | "spending") => void;
  } = $props();

  const HEIGHT = 120;
  let asTable = $state(false);
  let over = $state<string | null>(null);

  const top = $derived(Math.max(1, ...months.flatMap((m) => [m.income, m.spent])));
  const read = $derived(months.find((m) => m.month === over) ?? months.find((m) => m.month === month) ?? months[months.length - 1]);
  /** The open month against the one before it, not the last two columns. */
  const summary = $derived.by(() => {
    if (!before || ![before, opened].some((m) => m.income || m.spent)) return null;
    const more = opened.spent - before.spent;
    const you = running ? "So far you spent" : "You spent";
    const than = `than in ${monthName(before.month)}`;
    return Math.abs(more) < 0.005
      ? `${you} as much as in ${monthName(before.month)}.`
      : `${you} ${show(Math.abs(more))} ${more > 0 ? "more" : "less"} ${than}.`;
  });
  /** A column with a round top, standing on the line. */
  const column = (x: number, value: number) => {
    const h = Math.max(0, (value / top) * HEIGHT);
    const r = Math.min(3, h);
    return `M${x},${HEIGHT} v${r - h} q0,${-r} ${r},${-r} h${16 - 2 * r} q${r},0 ${r},${r} v${h - r} z`;
  };
</script>

{#snippet key(name: string, colour: string, value: number)}
  <span class="flex items-center gap-1.5"><span class="size-2.5 rounded-sm {colour}"></span>{name} <span class="font-medium tabular-nums">{show(value)}</span></span>
{/snippet}

<Block title="By month">
  {#snippet action()}
    <Button variant="ghost" size="sm" onclick={() => (asTable = !asTable)}>{asTable ? "Show as chart" : "Show as table"}</Button>
  {/snippet}
  {#if summary}<p class="mb-3 text-muted-foreground">{summary}</p>{/if}
  {#if asTable}
    <table class="w-full">
      <thead class="text-xs text-muted-foreground">
        <tr class="border-b"><th class="py-1.5 text-left font-medium">Month</th><th class="text-right font-medium">Income</th><th class="text-right font-medium">Spent</th></tr>
      </thead>
      <tbody>
        {#each [...months].reverse() as m (m.month)}
          <tr class="border-b last:border-0">
            <th class="py-1.5 text-left font-normal">
              <button type="button" class="rounded-sm hover:underline focus-visible:ring-2 focus-visible:ring-ring" onclick={() => onpick(m.month)}>{monthName(m.month)}</button>
            </th>
            {#each [["income", m.income], ["spending", m.spent]] as const as [counts, value] (counts)}
              <td class="text-right">
                <button
                  type="button"
                  class="rounded-sm tabular-nums hover:underline focus-visible:ring-2 focus-visible:ring-ring"
                  aria-label="{counts === 'income' ? 'Income' : 'Spent'} in {monthName(m.month)}: {show(value)}"
                  onclick={() => onrows(m.month, counts)}
                >{show(value)}</button>
              </td>
            {/each}
          </tr>
        {/each}
      </tbody>
    </table>
  {:else}
    <div class="mb-3 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs">
      <span class="w-full text-muted-foreground">{monthName(read.month)}</span>
      {@render key("Income", "bg-success", read.income)}
      {@render key("Spent", "bg-muted-foreground", read.spent)}
    </div>
    <div class="flex" role="group" aria-label="Months">
      {#each months as m (m.month)}
        <button
          type="button"
          class={[
            "flex min-w-0 flex-1 flex-col items-center rounded-md pt-2 outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring",
            m.month === month && "bg-muted/70",
          ]}
          aria-label="{monthName(m.month)}: income {show(m.income)}, spent {show(m.spent)}"
          aria-current={m.month === month ? "true" : undefined}
          onclick={() => onpick(m.month)}
          onpointerenter={() => (over = m.month)}
          onpointerleave={() => (over = null)}
          onfocus={() => (over = m.month)}
          onblur={() => (over = null)}
        >
          <svg viewBox="0 0 34 {HEIGHT}" class="h-[120px] w-[34px]" aria-hidden="true">
            <path d={column(0, m.income)} class="fill-success" />
            <path d={column(18, m.spent)} class="fill-muted-foreground" />
          </svg>
          <span class="w-full border-t py-1.5 text-center text-xs {m.month === month ? 'font-medium' : 'text-muted-foreground'}">{monthName(m.month).slice(0, 3)}</span>
        </button>
      {/each}
    </div>
  {/if}
</Block>
