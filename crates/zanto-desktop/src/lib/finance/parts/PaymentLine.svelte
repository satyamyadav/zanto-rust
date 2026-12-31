<script lang="ts">
  import type { Tx } from "$lib/ipc";
  import { amount, day } from "$lib/format";

  /** One payment outside the big list: a side of a pair or of a transfer. `label` says whose it is.
   * What differs from `other` is marked. */
  let { payment: t, code = false, label, other }: { payment: Tx; code?: boolean; label?: string; other?: Tx } = $props();
  const laterOrEarlier = $derived(other && other.date !== t.date);
  const moreOrLess = $derived(other && other.amount !== t.amount);
  const money = $derived(amount(t.direction === "in" ? t.amount : -t.amount, t.currency, { plus: true, code }));
</script>

{#snippet differs(text: string)}
  <mark class="rounded bg-warning-soft px-1 font-semibold text-warning-soft-foreground">{text}<span class="sr-only">, differs</span></mark>
{/snippet}

<span class="flex min-w-0 flex-1 items-start justify-between gap-3">
  <span class="min-w-0">
    {#if label}<span class="block text-xs font-medium text-muted-foreground">{label}</span>{/if}
    <span class="block break-words">{t.name}</span>
    <span class="block text-xs break-words text-muted-foreground">{#if laterOrEarlier}{@render differs(day(t.date))}{:else}{day(t.date)}{/if} · {t.account}{t.statement ? ` · ${t.statement.file}` : label ? "" : " · typed by you"}</span>
  </span>
  <span class={["whitespace-nowrap tabular-nums", label && "self-end"]}>{#if moreOrLess}{@render differs(money)}{:else}{money}{/if}</span>
</span>
