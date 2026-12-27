<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import { month as name } from "$lib/format";
  import ChevronLeft from "@lucide/svelte/icons/chevron-left";
  import ChevronRight from "@lucide/svelte/icons/chevron-right";
  import Select from "./Select.svelte";

  let { month, months, all = false, other = false, onpick }: {
    /** null: all months. */
    month: string | null;
    /** Newest first. */
    months: string[];
    /** Also offers all months together. */
    all?: boolean;
    /** Days are chosen that aren't one month. */
    other?: boolean;
    onpick: (month: string | null) => void;
  } = $props();

  const list = $derived([...new Set([...months, ...(month ? [month] : [])])].sort().reverse());
  const at = $derived(month ? list.indexOf(month) : -1);
  const [older, newer] = $derived([month ? list[at + 1] : list[0], month ? list[at - 1] : undefined]);
</script>

<div role="group" aria-label="Month" class="flex items-center">
  <Button variant="ghost" size="icon" disabled={!older} aria-label="Earlier month" title="Earlier month" onclick={() => onpick(older!)}><ChevronLeft /></Button>
  <Select
    aria-label="Month"
    class="w-auto border-transparent bg-transparent font-medium hover:border-input dark:bg-transparent"
    value={other ? "other" : (month ?? "")}
    onchange={(e) => onpick(e.currentTarget.value || null)}
  >
    {#if other}<option value="other" disabled>Chosen days</option>{/if}
    {#if all}<option value="">All months</option>{/if}
    {#each list as m (m)}<option value={m}>{name(m)}</option>{/each}
  </Select>
  <Button variant="ghost" size="icon" disabled={!newer} aria-label="Later month" title="Later month" onclick={() => onpick(newer!)}><ChevronRight /></Button>
</div>
