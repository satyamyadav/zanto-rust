<script lang="ts">
  import type { BlockData } from "$lib/ipc";

  let { data, label }: { data: BlockData["table"]; label: string } = $props();
  const right = (align?: string) => (align === "right" ? "text-right tabular-nums" : "text-left");
</script>

<!-- Scrolls inside the card. It takes the focus, so that the keys can scroll it. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div class="max-h-96 overflow-auto" role="region" aria-label={label} tabindex="0">
  <table class="w-full border-collapse">
    <thead class="sticky top-0 bg-card">
      <tr>{#each data.columns as c (c.key)}<th class={["border-b px-2 py-1 font-medium whitespace-nowrap", right(c.align)]}>{c.label}</th>{/each}</tr>
    </thead>
    <tbody>
      {#each data.rows as row, i (i)}
        <tr class="border-b last:border-0">
          {#each data.columns as c (c.key)}<td class={["px-2 py-1", right(c.align)]}>{row[c.key] ?? ""}</td>{/each}
        </tr>
      {/each}
    </tbody>
  </table>
</div>
