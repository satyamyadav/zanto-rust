<script lang="ts">
  import type { Tx } from "$lib/ipc";
  import { amount, day } from "$lib/format";

  /** One payment outside the big list: a side of a pair or of a transfer. */
  let { payment: t, code = false }: { payment: Tx; code?: boolean } = $props();
</script>

<span class="flex min-w-0 flex-1 items-start justify-between gap-3">
  <span class="min-w-0">
    <span class="block break-words">{t.name}</span>
    <span class="block text-xs break-words text-muted-foreground">{day(t.date)} · {t.account} · {t.statement?.file ?? "typed by you"}</span>
  </span>
  <span class="whitespace-nowrap tabular-nums">{amount(t.direction === "in" ? t.amount : -t.amount, t.currency, { plus: true, code })}</span>
</span>
