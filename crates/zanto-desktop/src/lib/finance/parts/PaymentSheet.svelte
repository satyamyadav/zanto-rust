<script lang="ts">
  import Sheet from "$lib/components/Sheet.svelte";
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { day } from "$lib/format";
  import { ipc, type Account, type Category, type Direction, type Tx, type TxFields } from "$lib/ipc";
  import { clearDraft, draft } from "$lib/stores/drafts.svelte";
  import { live } from "$lib/stores/live.svelte";
  import { say } from "$lib/stores/toast.svelte";
  import { act, deletePayments, makeRule, payment, tryAct, undo } from "./act";
  import CategorySelect from "./CategorySelect.svelte";
  import { isDay, today } from "./days";
  import Field from "./Field.svelte";
  import Line from "./Line.svelte";
  import { AMOUNT_HINT, amountText, parseAmount } from "./money";
  import PaymentLine from "./PaymentLine.svelte";
  import Select from "./Select.svelte";
  import { hasPayments } from "./words";

  /** Everything about one payment, or a new one. Mount it again for the next. */
  let { tx, accounts, categories, onother, ontransfer, onclosed }: {
    tx?: Tx;
    accounts: Account[];
    categories: Category[];
    /** Opens the other side of a transfer. */
    onother: (t: Tx) => void;
    ontransfer: (t: Tx) => void;
    onclosed: () => void;
  } = $props();

  type Form = { direction: Direction; amount: string; name: string; date: string; accountId: number | null; category: string | null; note: string };
  // svelte-ignore state_referenced_locally
  const isOpen = accounts.filter((a) => !a.closed && hasPayments(a));
  const fields = (t?: Tx): Form =>
    t
      ? { direction: t.direction, amount: amountText(t.amount, t.currency), name: t.name, date: t.date, accountId: t.accountId, category: t.category, note: t.note }
      : { direction: "out", amount: "", name: "", date: today(), accountId: isOpen.length === 1 ? isOpen[0].id : null, category: null, note: "" };

  // svelte-ignore state_referenced_locally
  const key = `transaction:${tx?.id ?? "new"}`;
  // svelte-ignore state_referenced_locally
  const form = draft(key, fields(tx));
  let open = $state(true);
  $effect(() => {
    if (!open) onclosed();
  });

  // As it is now: another change may have been made while this is open.
  const saved = live(async () => (tx ? { row: await payment(tx) } : undefined), "finance");
  const now = $derived(saved.data?.row ?? tx);
  const other = live(async () => {
    const pair = now?.transfer;
    return pair ? payment({ id: pair.otherId, amount: pair.otherAmount }) : null;
  }, "finance");

  const account = $derived(accounts.find((a) => a.id === form.value.accountId));
  const currency = $derived(account?.currency ?? now?.currency ?? isOpen[0]?.currency ?? "USD");
  // Another currency would change what the amount means.
  const choices = $derived(accounts.filter((a) => a.id === now?.accountId || (!a.closed && hasPayments(a) && (!now || a.currency === now.currency))));
  const amount = $derived(parseAmount(form.value.amount, currency));
  const linked = $derived(!!now?.transfer);
  const transfer = $derived(linked || now?.excluded === "transfer");
  const canSave = $derived(!!amount && amount > 0 && !!form.value.name.trim() && isDay(form.value.date) && !!account);

  // Suggestions from earlier names.
  const names = live(async () => {
    const text = form.value.name.trim();
    if (tx || text.length < 2) return [];
    const { rows } = await ipc.financeQuery("transactions", { filter: { text }, offset: 0, limit: 50 });
    return [...new Set(rows.map((r) => r.name))].slice(0, 8);
  });

  async function save() {
    const v = $state.snapshot(form.value) as Form;
    const next: TxFields = { ...v, name: v.name.trim(), amount: amount!, accountId: v.accountId! };
    if (now) {
      const set = Object.fromEntries(Object.entries(next).filter(([k, value]) => value !== now[k as keyof Tx])) as Partial<TxFields>;
      if (Object.keys(set).length) await act("update_transaction", { id: now.id, set }, `Changed ${next.name}`);
    } else {
      const { category, ...rest } = next;
      const added = await act("add_transaction", category ? next : rest, `Added ${next.name}`);
      const row = await payment({ ...next, id: added.id }).catch(() => null);
      const more = [
        ...(!category && row?.category ? [`A rule put it in ${row.category}.`] : []),
        ...(added.beforeBalance ? ["It is before your balance date, so the balance stays."] : []),
      ];
      if (more.length) say(`Added ${next.name}. ${more.join(" ")}`, () => undo([added.change!]));
    }
    clearDraft(key);
  }

  async function remove() {
    if (await deletePayments([now!.id], linked)) {
      clearDraft(key);
      open = false;
    }
  }
  async function notATransfer() {
    const t = now!;
    const done = await tryAct("unlink_transfer", { id: t.id }, (a) =>
      a.removedFrom ? `No longer a transfer. The line on ${a.removedFrom.name} is removed.` : "No longer a transfer. It counts again.",
    );
    // This was that line.
    if (done?.removedFrom?.id === t.accountId) open = false;
  }
  async function monthlyBill() {
    const done = await tryAct("dismiss", { kind: "bill", key: String(now!.id) }, `${now!.name} is now one of your subscriptions`);
    if (done && done.change === null) say("This is one of your subscriptions already.");
  }
  const listId = `names-${Math.random().toString(36).slice(2)}`;
</script>

{#snippet action(label: string, onclick: () => unknown)}
  <Button variant="outline" size="sm" class="h-auto max-w-full py-1 text-left whitespace-normal" disabled={form.changed} {onclick}>{label}</Button>
{/snippet}

<Sheet
  bind:open
  title={tx ? "Payment" : "Add a payment"}
  changed={form.changed}
  {canSave}
  saveLabel={tx ? "Save" : "Add"}
  onsave={save}
  ondiscard={() => clearDraft(key)}
  more={tx && saved.data?.row !== null ? deletes : undefined}
>
  <div class="space-y-4">
    {#if tx && saved.data?.row === null}
      <Line warn>This payment was deleted or moved meanwhile.</Line>
    {:else if now && form.isOld(fields(now))}
      <Line warn>
        This was changed meanwhile.
        {#snippet actions()}<Button variant="outline" size="sm" onclick={() => form.reset(fields(now))}>Load the new version</Button>{/snippet}
      </Line>
    {/if}

    <fieldset disabled={linked}>
      <legend class="sr-only">In or out</legend>
      <div class="grid grid-cols-2 gap-1 rounded-lg bg-muted p-1">
        {#each [["out", "Money out"], ["in", "Money in"]] as const as [value, label] (value)}
          <label class="flex h-7 cursor-pointer items-center justify-center rounded-md font-medium text-muted-foreground has-checked:bg-card has-checked:text-foreground has-checked:shadow-sm has-focus-visible:ring-2 has-focus-visible:ring-ring">
            <input type="radio" class="sr-only" {value} bind:group={form.value.direction} />{label}
          </label>
        {/each}
      </div>
    </fieldset>
    <div class="grid grid-cols-2 gap-3">
      <Field label={account || now ? `Amount (${currency})` : "Amount"} error={form.value.amount.trim() && !amount && AMOUNT_HINT}>
        <Input bind:value={form.value.amount} inputmode="decimal" autocomplete="off" class="text-right tabular-nums" disabled={linked} />
      </Field>
      <Field label="Date"><Input type="date" bind:value={form.value.date} /></Field>
    </div>
    <Field label="Name">
      <Input bind:value={form.value.name} autocomplete="off" list={listId} placeholder={tx ? "" : "For example Green Basket"} />
    </Field>
    <datalist id={listId}>{#each names.data ?? [] as name (name)}<option value={name}></option>{/each}</datalist>
    <Field label="Account" hint={linked ? "Amount and account belong to the transfer. Take it apart first to change them." : undefined}>
      <Select bind:value={form.value.accountId} disabled={linked}>
        {#if form.value.accountId === null}<option value={null} disabled>Choose an account</option>{/if}
        {#each choices as a (a.id)}<option value={a.id}>{a.name}</option>{/each}
      </Select>
    </Field>
    {#if !transfer}
      <Field label="Category" hint={tx || form.value.category ? undefined : "If you leave this open, a rule may fill it in."}>
        <CategorySelect value={form.value.category} {categories} onpick={(c) => (form.value.category = c)} />
      </Field>
    {/if}
    <Field label="Note">
      <textarea
        bind:value={form.value.note}
        rows="2"
        class="w-full resize-y rounded-lg border border-input bg-transparent px-2.5 py-1.5 outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 dark:bg-input/30"
      ></textarea>
    </Field>

    {#if now && saved.data?.row !== null}
      {#if now.statement}
        {@const s = now.statement}
        <div class="space-y-1 rounded-lg bg-muted px-3 py-2 text-xs">
          <div class="break-words text-muted-foreground">From {s.file}, page {s.page}, line {s.line}</div>
          {#if s.text}<div class="break-words">{s.text}</div>{/if}
        </div>
      {/if}

      {#if transfer}
        <div class="space-y-3 rounded-lg border p-3">
          {#if other.data}
            {@const side = other.data}
            <div class="text-xs font-medium text-muted-foreground">{now.direction === "out" ? "Went to" : "Came from"}</div>
            <button type="button" class="flex w-full rounded-md text-left outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50" disabled={form.changed} onclick={() => { open = false; onother(side); }}>
              <PaymentLine payment={side} code={side.currency !== now.currency} />
            </button>
          {:else if !linked}
            <p>A transfer with no payment on the other side. It counts neither as income nor as spending.</p>
          {/if}
          <div class="flex flex-wrap gap-2">
            <!-- Marked without another side: one can still be chosen. -->
            {#if !linked && accounts.some((a) => a.id !== now!.accountId && !a.closed)}
              {@render action("Choose the account…", () => { open = false; ontransfer(now!); })}
            {/if}
            {@render action("Not a transfer", notATransfer)}
          </div>
        </div>
      {:else}
        <div class="space-y-2">
          <div class="flex flex-wrap gap-2">
            {@render action("This is a transfer…", () => { open = false; ontransfer(now!); })}
            {#if now.excluded}
              {@render action("Count this again", () => tryAct("set_excluded", { ids: [now!.id], value: null }, `${now!.name} counts again`))}
            {:else}
              {@render action("Don't count this", () => tryAct("set_excluded", { ids: [now!.id], value: "other" }, `${now!.name} no longer counts as income or spending`))}
            {/if}
            {#if now.category}
              {@render action(`Always use ${now.category} for ${now.name}`, () => makeRule({ contains: now!.shop, category: now!.category!, name: now!.name }))}
            {/if}
            {#if now.direction === "out" && !now.excluded}{@render action("This is a monthly bill", monthlyBill)}{/if}
          </div>
          {#if form.changed}<p class="text-xs text-muted-foreground">Save your changes first to use these.</p>{/if}
          {#if now.excluded}<p class="text-xs text-muted-foreground">Not counted as income or spending. The balance of {now.account} still includes it.</p>{/if}
        </div>
      {/if}
      {#if now.edited}<p class="text-xs text-muted-foreground">You have changed this payment.</p>{/if}
    {/if}
    {#if saved.error}<p role="alert" class="text-destructive-soft-foreground">{saved.error}</p>{/if}
  </div>
</Sheet>

{#snippet deletes()}
  <Button variant="destructive" onclick={remove}>{linked ? "Delete both sides" : "Delete"}</Button>
{/snippet}
