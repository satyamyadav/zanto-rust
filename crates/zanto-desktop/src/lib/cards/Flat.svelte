<script lang="ts">
  import type { BlockData } from "$lib/ipc";
  import { money } from "./money";

  /** Flat bars with name and amount. A minus amount and an unknown one have no bar. */
  let { data, label }: { data: BlockData["chart"]; label: string } = $props();

  const currency = $derived(data.currency ?? "");
  const top = $derived(Math.max(0, ...data.series.flatMap((s) => s.values.map((v) => v ?? 0))) || 1);
  const several = $derived(data.series.length > 1);
  /** Of payments: a month before the first one. */
  const none = $derived(data.report?.show === "balances" ? "unknown" : "no data");
  /** "Budget (EUR)": "Budget". The amounts have the currency. */
  const short = (name: string) => name.replace(` (${currency})`, "");
  const colour = (at: number) => (several && at === 0 ? "bg-muted-foreground/60" : "bg-primary");
</script>

<ul class="space-y-2" aria-label={label}>
  {#each data.labels as name, i (i)}
    <li>
      {#if several}<div class="truncate" title={data.full?.[name] ?? name}>{name}</div>{/if}
      {#each data.series as s, n (n)}
        {@const value = s.values[i]}
        <div class="flex items-baseline justify-between gap-3">
          {#if several}
            <span class="min-w-0 truncate text-xs text-muted-foreground">{short(s.name)}</span>
          {:else}
            <span class="min-w-0 truncate" title={data.full?.[name] ?? name}>{name}</span>
          {/if}
          <span class="shrink-0 tabular-nums">{value === null ? none : money(value, currency, { code: true })}</span>
        </div>
        <div class="mt-0.5 h-2" aria-hidden="true">
          {#if value !== null && value > 0}
            <div data-bar class="h-full min-w-0.5 rounded-r-full {colour(n)}" style:width="{(value / top) * 100}%"></div>
          {/if}
        </div>
      {/each}
    </li>
  {/each}
</ul>
