<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import { amount } from "$lib/format";
  import type { Category, Shop } from "$lib/ipc";
  import { usePlace } from "$lib/stores/nav.svelte";
  import { makeRule } from "./act";
  import CategorySelect from "./CategorySelect.svelte";
  import SuggestCategories from "./SuggestCategories.svelte";
  import { assistant } from "$lib/stores/assistant.svelte";
  import { steady } from "./steady";
  import { some } from "./words";

  const nav = usePlace();
  /** One choice per shop: it sorts the payments and is remembered as a rule. */
  let { shops, categories, code }: { shops: Shop[]; categories: Category[]; code: boolean } = $props();

  const PART = 50;
  let shown = $state(PART);
  let table = $state<HTMLElement>();
  let next: number | null = null;
  /** Suggested categories by shop, not applied yet. */
  let picks = $state<Record<string, string>>({});

  async function pick(s: Shop, category: string | null) {
    // A suggestion is only changed here; "Apply" does it.
    if (s.shop in picks) {
      if (category) picks[s.shop] = category;
      else delete picks[s.shop];
      return true;
    }
    if (!category) return false;
    const at = shops.indexOf(s);
    const done = await makeRule({ contains: s.shop, category, name: s.name }, s.count);
    if (done) next = at;
    return done;
  }
  // The row goes away: the focus goes to the next shop.
  $effect(() => {
    shops;
    if (next !== null && document.activeElement === document.body) table?.querySelectorAll("select")[Math.min(next, shops.length - 1)]?.focus();
    next = null;
  });
</script>

{#if assistant.on}<SuggestCategories {shops} {categories} bind:picks />{/if}
<div class="overflow-clip rounded-xl border bg-card">
  <table bind:this={table} class="w-full table-fixed" aria-label="Shops without a category">
    <thead class="text-xs text-muted-foreground">
      <tr class="border-b">
        <th class="py-2 pl-4 text-left font-medium">Shop</th>
        <th class="hidden w-36 py-2 pr-2 text-right font-medium @lg:table-cell">Total</th>
        <th class="w-40 py-2 pr-4 pl-2 text-left font-medium @lg:w-48">Category</th>
      </tr>
    </thead>
    <tbody use:steady>
      {#each shops.slice(0, shown) as s (s.shop)}
        {@const sums = s.sums.map((x) => amount(x.in - x.out, x.currency, { code, plus: true })).join(", ")}
        <tr class="border-b last:border-0">
          <td class="py-2 pl-4">
            <button type="button" class="block max-w-full truncate rounded-sm text-left outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring" title={s.name} onclick={() => nav.go({ kind: "transactions", filter: { text: s.shop, categories: [null], counts: "both" } })}>{s.name}</button>
            <span class="block text-xs text-muted-foreground">{some(s.count, "payment")}<span class="tabular-nums @lg:hidden">{" · "}{sums}</span></span>
          </td>
          <td class="hidden py-2 pr-2 text-right tabular-nums @lg:table-cell">{sums}</td>
          <td class="py-2 pr-4 pl-2"><CategorySelect label="Category for {s.name}" none="Choose…" value={picks[s.shop] ?? null} {categories} onpick={(c) => pick(s, c)} /></td>
        </tr>
      {/each}
    </tbody>
  </table>
</div>
{#if shops.length > shown}<Button variant="ghost" class="mt-2" onclick={() => (shown += PART)}>Show more ({shops.length - shown})</Button>{/if}
