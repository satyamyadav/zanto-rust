<script lang="ts">
  import type { BlockData } from "$lib/ipc";

  let { data, label, full }: {
    data: BlockData["table"];
    label: string;
    /** Of what zanto drew: the whole of a name. Long names are cut, with it on hover. */
    full?: (name: string) => string;
  } = $props();
  const right = (align?: string) => (align === "right" ? "text-right tabular-nums" : "text-left");
  /** Several columns of numbers: less room for each. */
  const many = $derived(!!full && data.columns.length > 2);
  const pad = $derived(many ? "px-1 py-1 first:pl-0 last:pr-0 @sm:px-2" : "px-2 py-1");
</script>

<!-- Scrolls inside the card. It takes the focus, so that the keys can scroll it. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div class="max-h-96 overflow-auto" role="region" aria-label={label} tabindex="0">
  <table class={["w-full border-collapse", many && "text-xs @sm:text-sm"]}>
    <thead class="sticky top-0 bg-card">
      <tr>{#each data.columns as c (c.key)}<th class={["border-b font-medium", pad, !many && "whitespace-nowrap", right(c.align)]}>{c.label}</th>{/each}</tr>
    </thead>
    <tbody>
      {#each data.rows as row, i (i)}
        <tr class="border-b last:border-0">
          {#each data.columns as c, at (c.key)}
            <td class={[pad, right(c.align), full && c.align === "right" && "whitespace-nowrap"]}>
              {#if full && at === 0}
                <div class={["truncate @lg:max-w-72", many ? "max-w-24 @sm:max-w-40" : "max-w-40"]} title={full(String(row[c.key] ?? ""))}>{row[c.key] ?? ""}</div>
                {#if row.note}<div class={["text-xs text-muted-foreground @lg:w-72", many ? "w-24 @sm:w-40" : "w-40"]}>{row.note}</div>{/if}
              {:else}{row[c.key] ?? ""}{/if}
            </td>
          {/each}
        </tr>
      {/each}
    </tbody>
  </table>
</div>
