<script lang="ts">
  import { month } from "$lib/format";
  import type { BlockData } from "$lib/ipc";
  import { money, units } from "./money";

  /** By month: upright bars, or a line for balances. Every month is named. A month has a
   * button with its amounts as text, for the keys, VoiceOver and a tap. */
  let { data, label }: { data: BlockData["chart"]; label: string } = $props();

  const currency = $derived(data.currency ?? "");
  const line = $derived(data.type === "line");
  const values = $derived(data.series.flatMap((s) => s.values.flatMap((v) => (v === null ? [] : [v]))));

  /** The next round number: the end of the axis. */
  function round(n: number) {
    if (n <= 0) return 0;
    const unit = 10 ** Math.floor(Math.log10(n));
    return [1, 2, 4, 5, 10].map((f) => f * unit).find((v) => v >= n)!;
  }
  const above = $derived(round(Math.max(0, ...values)));
  const below = $derived(round(-Math.min(0, ...values)));
  /** A line stands only where a whole number of the smallest unit is: its label says it. */
  const unit = $derived(units(currency));
  const whole = (v: number, to: (n: number) => number) => to(v * unit) / unit;
  // Neither side less than a quarter of the other, or the axis would write over itself.
  const top = $derived(above && Math.max(above, whole(below / 4, Math.ceil)));
  const low = $derived(below && -Math.max(below, whole(above / 4, Math.ceil)));
  const span = $derived(top - low || 1);
  /** From the top of the plot, in percent. */
  const at = (v: number) => ((top - v) / span) * 100;
  const ticks = $derived([...new Set([top, low < 0 ? 0 : whole(top / 2, Math.round), low])]);

  /** "Nov 2026": the month, and "’26" where the year changes. Four digits don't fit a column. */
  const names = $derived(
    data.labels.map((l, i) => {
      const [name, year] = l.split(" ");
      return { name, year: !year || year === data.labels[i - 1]?.split(" ")[1] ? "" : `’${year.slice(2)}` };
    }),
  );
  const named = (i: number) => (data.months?.length === data.labels.length ? month(data.months[i]) : data.labels[i]);
  const said = (i: number) => {
    const all = data.series.map((s) => {
      const value = s.values[i];
      const text = value === null ? (data.report?.show === "balances" ? "unknown" : "no data") : money(value, currency, { code: true });
      return data.series.length > 1 ? `${s.name.replace(` (${currency})`, "")} ${text}` : text;
    });
    return `${named(i)}: ${all.join(", ")}`;
  };

  let over = $state<number | null>(null);
  const last = $derived(Math.max(0, data.labels.findLastIndex((_, i) => data.series.some((s) => s.values[i] !== null))));
  const read = $derived(over !== null && over < data.labels.length ? over : last);

  /** The line, broken where nobody knows the value. */
  const parts = (series: (number | null)[]) => {
    const all: string[][] = [[]];
    series.forEach((v, i) => (v === null ? all.push([]) : all.at(-1)!.push(`${i + 0.5},${at(v)}`)));
    return all.filter((p) => p.length > 1).map((p) => p.join(" "));
  };
</script>

<p class="mb-2 text-sm font-medium tabular-nums">{said(read)}</p>
<div class="flex gap-2">
  <!-- The axis. The hidden texts give it its width. -->
  <div class="relative h-40 shrink-0 text-right text-[0.6875rem] text-muted-foreground tabular-nums" aria-hidden="true" data-axis>
    {#each ticks as tick (tick)}<div class="invisible h-0">{money(tick, currency)}</div>{/each}
    {#each ticks as tick (tick)}<div class="absolute right-0 -translate-y-1/2" style:top="{at(tick)}%">{money(tick, currency)}</div>{/each}
  </div>
  <div class="min-w-0 flex-1">
    <div class="relative h-40">
      {#each ticks as tick (tick)}<div class="absolute inset-x-0 border-t {tick === 0 ? 'border-foreground/30' : 'border-border'}" style:top="{at(tick)}%"></div>{/each}
      {#if line}
        <svg viewBox="0 0 {data.labels.length} 100" preserveAspectRatio="none" class="absolute inset-0 h-full w-full overflow-visible text-primary" aria-hidden="true">
          {#each data.series as s, n (n)}
            {#each parts(s.values) as points, i (i)}<polyline {points} fill="none" stroke="currentColor" stroke-width="2" vector-effect="non-scaling-stroke" />{/each}
          {/each}
        </svg>
      {/if}
      <div class="absolute inset-0 flex" role="group" aria-label={label}>
        {#each data.labels as _, i (i)}
          <button
            type="button"
            class="relative min-w-0 flex-1 rounded-sm outline-none hover:bg-foreground/5 focus-visible:ring-2 focus-visible:ring-ring"
            aria-label={said(i)}
            title={said(i)}
            onclick={() => (over = i)}
            onpointerenter={() => (over = i)}
            onpointerleave={() => (over = null)}
            onfocus={() => (over = i)}
            onblur={() => (over = null)}
          >
            {#each data.series as s, n (n)}
              {@const value = s.values[i]}
              {#if value !== null && line}
                <span data-point class="absolute left-1/2 size-1.5 -translate-x-1/2 -translate-y-1/2 rounded-full bg-primary" style:top="{at(value)}%"></span>
              {:else if value !== null && value !== 0}
                <span
                  data-bar
                  class="absolute bg-primary {value > 0 ? 'rounded-t-sm' : 'rounded-b-sm'}"
                  style:left="{15 + (70 / data.series.length) * n}%"
                  style:width="{70 / data.series.length}%"
                  style:top="{at(Math.max(0, value))}%"
                  style:height="{(Math.abs(value) / span) * 100}%"
                ></span>
              {/if}
            {/each}
          </button>
        {/each}
      </div>
    </div>
    <div class="mt-1 flex text-[0.625rem] leading-tight text-muted-foreground @sm:text-xs" aria-hidden="true" data-months>
      {#each names as n, i (i)}
        <!-- Upright where the card is too narrow for them side by side. -->
        <div class="flex min-w-0 flex-1 justify-center text-center">
          <div class="@max-xs:rotate-180 @max-xs:whitespace-nowrap @max-xs:[writing-mode:vertical-rl]">
            <span class="block @max-xs:inline">{n.name}</span> <span class="block @max-xs:inline">{n.year}</span>
          </div>
        </div>
      {/each}
    </div>
  </div>
</div>
