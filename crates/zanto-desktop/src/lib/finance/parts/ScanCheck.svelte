<script lang="ts">
  import { onMount, tick } from "svelte";
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { day } from "$lib/format";
  import { ipc, type Statement, type StatementRow } from "$lib/ipc";
  import { say } from "$lib/stores/toast.svelte";
  import Check from "@lucide/svelte/icons/check";
  import { AMOUNT_HINT, amountText, parseAmount } from "./money";
  import { some } from "./words";

  /** A scanned statement, checked beside the picture of its page: a yes for every payment and both balances. */
  let { s, money, card, onedit, onignore }: {
    s: Statement;
    money: (value: number, plus?: boolean) => string;
    /** Its balances are money owed, printed without the minus. */
    card: boolean;
    onedit: (row: StatementRow | null, after: StatementRow | null) => void;
    onignore: (row: StatementRow) => void;
  } = $props();

  const todo = (r: StatementRow) => !r.ignored && !r.confirmed;
  const left = $derived(s.rows.filter(todo).length);
  let picked = $state<number | null>(null);
  const chosen = $derived(s.rows.find((r) => r.id === picked) ?? s.rows.find(todo) ?? s.rows[0]);
  // A payment the user added is on no page.
  const page = $derived(chosen?.page || 1);
  const id = $derived(s.id);
  const picture = $derived(ipc.financeQuery("scan_page", { id, page }));
  const pages = $derived(Math.max(1, ...s.rows.map((r) => r.page)));

  let list = $state<HTMLElement>();
  const yesButton = (row: number) => list?.querySelector<HTMLElement>(`[data-yes="${row}"]`);
  onMount(() => {
    if (chosen) yesButton(chosen.id)?.focus();
  });

  async function yes(row: StatementRow) {
    const at = s.rows.findIndex((r) => r.id === row.id);
    const next = [...s.rows.slice(at + 1), ...s.rows.slice(0, at)].find(todo);
    try {
      await ipc.financeAction("confirm_statement_row", { id: row.id });
    } catch (e) {
      return say(String(e));
    }
    picked = next?.id ?? row.id;
    await tick();
    if (next) yesButton(next.id)?.focus();
  }

  // ── Balances, as the statement prints them ──
  const shown = (v: number | null) => (v === null ? "" : amountText(card ? -v : v, s.currency));
  let typed = $state<{ opening?: string; closing?: string }>({});
  const balances = $derived(
    (["opening", "closing"] as const).map((which) => {
      const text = typed[which] ?? shown(s[which]);
      const value = parseAmount(text, s.currency);
      // A changed field has not been confirmed.
      const ok = (which === "opening" ? s.openingOk : s.closingOk) === true && text === shown(s[which]);
      return { which, text, value, ok, name: card ? (which === "opening" ? "Owed at the start" : "Owed at the end") : which === "opening" ? "Balance at the start" : "Balance at the end" };
    }),
  );
  async function confirmBalance(e: Event, which: "opening" | "closing", value: number | null) {
    e.preventDefault();
    if (value === null) return;
    try {
      await ipc.financeAction("confirm_statement_balance", { id, which, amount: card && value !== 0 ? -value : value });
      delete typed[which];
    } catch (error) {
      say(String(error));
    }
  }
</script>

<div class="grid items-start gap-4 @3xl:grid-cols-2">
  <figure class="top-(--page-header) max-h-[45vh] overflow-y-auto rounded-xl border bg-card @3xl:sticky @3xl:max-h-[75vh]">
    {#await picture}
      <p class="p-4 text-muted-foreground">Loading the picture…</p>
    {:then p}
      <div class="relative">
        <img src={p.image} alt="Page {page} of the scanned statement" class="block w-full" />
        {#if chosen?.place != null && chosen.page === page}
          <!-- The frame follows the chosen payment into view. -->
          {#key chosen.id}
            <div
              data-frame
              class="pointer-events-none absolute inset-x-1 h-[2.6%] rounded-sm border-2 border-primary bg-primary/10"
              style:top="calc({chosen.place * 100}% - 1.3%)"
              {@attach (frame: HTMLElement) => frame.scrollIntoView({ block: "nearest" })}
            ></div>
          {/key}
        {/if}
      </div>
    {:catch e}
      <p role="alert" class="p-4">{String(e)}</p>
    {/await}
    {#if pages > 1}<figcaption class="px-4 py-2 text-xs text-muted-foreground">Page {page} of {pages}</figcaption>{/if}
  </figure>

  <div class="min-w-0 space-y-3">
    <p role="status" class="font-medium">
      {left ? `${some(left, "payment")} left to check` : "Every payment is checked"}{balances.every((b) => b.ok) ? "" : ". Confirm both balances too"}.
    </p>
    <p class="text-xs text-muted-foreground">Compare each payment with the picture: the date, the name and the amount. Press Return for yes. A missing page or a wrong name can't be noticed by zanto.</p>

    {#each balances as b (b.which)}
      <form class="flex flex-wrap items-end gap-2" onsubmit={(e) => confirmBalance(e, b.which, b.value)}>
        <label class="space-y-1">
          <span class="block text-xs text-muted-foreground">{b.name}</span>
          <Input inputmode="decimal" autocomplete="off" class="w-36 text-right tabular-nums" value={b.text} oninput={(e) => (typed[b.which] = e.currentTarget.value)} />
        </label>
        {#if b.ok}
          <span class="flex h-8 items-center gap-1 text-xs text-success-soft-foreground"><Check class="size-4" />Confirmed</span>
        {:else}
          <Button type="submit" variant="outline" size="sm" disabled={b.value === null} aria-label="Yes, {b.name.toLowerCase()} is right">Yes, it's right</Button>
        {/if}
        {#if b.text.trim() && b.value === null}<span class="text-xs text-destructive-soft-foreground">{AMOUNT_HINT}</span>{/if}
      </form>
    {/each}

    <ul bind:this={list} aria-label="Scanned payments" class="divide-y overflow-clip rounded-xl border bg-card">
      {#each s.rows as r (r.id)}
        <li class={["space-y-1 px-3 py-2", r.id === chosen?.id && "bg-accent/40", todo(r) && r.doubt && "bg-warning-soft"]} aria-current={r.id === chosen?.id ? "true" : undefined}>
          <button type="button" class="flex w-full items-baseline gap-3 rounded-sm text-left outline-none focus-visible:ring-2 focus-visible:ring-ring" onclick={() => (picked = r.id)}>
            <span class={["min-w-0 flex-1 break-words", r.ignored && "text-muted-foreground line-through"]}>
              {r.description || "No name"}
              <span class="block text-xs text-muted-foreground">{day(r.date)}{r.ignored ? " · left out" : ""}{r.added ? " · added by you" : ""}</span>
            </span>
            <span class={["tabular-nums", r.ignored && "text-muted-foreground line-through"]}>{r.direction === null ? `? ${money(r.amount)}` : money(r.direction === "in" ? r.amount : -r.amount, true)}</span>
          </button>
          {#if r.doubt && !r.ignored}<p class="text-xs break-words text-warning-soft-foreground">{r.doubt}</p>{/if}
          <div class="flex flex-wrap items-center gap-2">
            {#if todo(r)}
              <Button size="xs" data-yes={r.id} aria-label="Yes, {r.description}, {day(r.date)} is right" onfocus={() => (picked = r.id)} onclick={() => yes(r)}>Yes</Button>
            {:else if !r.ignored}
              <span class="flex items-center gap-1 text-xs text-success-soft-foreground"><Check class="size-3.5" />Checked</span>
            {/if}
            <Button variant="ghost" size="xs" aria-label="Correct {r.description}, {day(r.date)}" onclick={() => onedit(r, null)}>Correct…</Button>
            <Button variant="ghost" size="xs" onclick={() => onedit(null, r)}>Add one below…</Button>
            <Button variant="ghost" size="xs" onclick={() => onignore(r)}>{r.ignored ? "Use it" : "Leave out"}</Button>
          </div>
        </li>
      {/each}
    </ul>
  </div>
</div>
