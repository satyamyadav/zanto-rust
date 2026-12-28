<script lang="ts">
  import type { BlockData } from "$lib/ipc";

  let { data, label }: { data: BlockData["chart"]; label: string } = $props();

  const [W, H] = [600, 240];
  const colour = (i: number) => `hsl(${(265 + i * 67) % 360} 65% 55%)`;
  const all = $derived(data.series.flatMap((s) => s.values.map((v) => v ?? 0)));
  const top = $derived(Math.max(0, ...all));
  const low = $derived(Math.min(0, ...all));
  const y = (v: number) => H - ((v - low) / (top - low || 1)) * H;
  const step = $derived(W / Math.max(1, data.labels.length));
  const x = (i: number) => step * i + step / 2;

  /** A pie shows the first series; below 0 has no slice. */
  const slices = $derived.by(() => {
    const values = (data.series[0]?.values ?? []).map((v) => Math.max(0, v ?? 0));
    const sum = values.reduce((a, b) => a + b, 0) || 1;
    let at = 0;
    return values.map((v, i) => {
      const from = at;
      at += v / sum;
      return { i, from, part: v / sum };
    });
  });
  const names = $derived(data.type === "pie" ? data.labels : data.series.map((s) => s.name));
  const points = (values: (number | null)[]) => values.flatMap((v, i) => (v === null ? [] : [`${x(i)},${y(v)}`])).join(" ");
</script>

{#if data.type === "pie"}
  <svg viewBox="-1.05 -1.05 2.1 2.1" class="mx-auto h-56" role="img" aria-label={label}>
    {#each slices as s (s.i)}
      <!-- A circle of radius 0.5 with a line of width 1 is a full disc. -->
      <circle r="0.5" fill="none" stroke={colour(s.i)} stroke-width="1" pathLength="1" stroke-dasharray="{s.part} {1 - s.part}" stroke-dashoffset={-s.from} transform="rotate(-90)">
        <title>{data.labels[s.i]}: {data.series[0].values[s.i]}</title>
      </circle>
    {/each}
  </svg>
{:else}
  <div class="flex justify-between text-xs text-muted-foreground"><span>{top}</span>{#if low < 0}<span>lowest {low}</span>{/if}</div>
  <svg viewBox="0 0 {W} {H}" preserveAspectRatio="none" class="h-56 w-full overflow-visible" role="img" aria-label={label}>
    <line x1="0" x2={W} y1={y(0)} y2={y(0)} stroke="currentColor" opacity="0.25" />
    {#each data.series as s, n (n)}
      {#if data.type === "bar"}
        {#each s.values as v, i (i)}
          {@const wide = (step * 0.8) / data.series.length}
          <rect x={step * i + step * 0.1 + wide * n} width={wide} y={Math.min(y(v ?? 0), y(0))} height={Math.abs(y(v ?? 0) - y(0))} fill={colour(n)}>
            <title>{data.labels[i]}: {v}</title>
          </rect>
        {/each}
      {:else}
        {#if data.type === "area" && points(s.values)}
          <polygon points="{x(0)},{y(0)} {points(s.values)} {x(data.labels.length - 1)},{y(0)}" fill={colour(n)} opacity="0.2" />
        {/if}
        <polyline points={points(s.values)} fill="none" stroke={colour(n)} stroke-width="2" vector-effect="non-scaling-stroke" />
      {/if}
    {/each}
  </svg>
  <div class="flex justify-between gap-2 text-xs text-muted-foreground">
    <span>{data.labels[0]}</span>{#if data.labels.length > 1}<span>{data.labels.at(-1)}</span>{/if}
  </div>
{/if}
{#if data.type === "pie" || data.series.length > 1}
  <ul class="mt-2 flex flex-wrap gap-x-4 gap-y-1 text-xs">
    {#each names as name, i (i)}<li class="flex items-center gap-1.5"><span class="size-2.5 rounded-full" style:background={colour(i)}></span>{name}</li>{/each}
  </ul>
{/if}
