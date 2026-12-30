<script lang="ts">
  import Sheet from "$lib/components/Sheet.svelte";
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { amount, day } from "$lib/format";
  import { ipc, type Account, type AccountType } from "$lib/ipc";
  import { clearDraft, draft } from "$lib/stores/drafts.svelte";
  import { live } from "$lib/stores/live.svelte";
  import { act, tryAct } from "./act";
  import { isDay, today } from "./days";
  import Field from "./Field.svelte";
  import Line from "./Line.svelte";
  import { AMOUNT_HINT, CURRENCIES, currencyHere, parseAmount } from "./money";
  import Select from "./Select.svelte";
  import { ACCOUNT_TYPES } from "./words";

  /** Mount it again for the next account. `deposits`: a new one may be a deposit or investment,
   * which only the Accounts page offers. */
  let { account, deposits = false, title, onsaved }: { account?: Account; deposits?: boolean; title?: string; onsaved?: (id: number) => void } = $props();

  type Form = { name: string; type: AccountType; currency: string; balance: string; date: string };
  const fields = (a?: Account, currency = currencyHere()): Form => ({
    name: a?.name ?? "", type: a?.type ?? "checking", currency: a?.currency ?? currency, balance: "", date: today(),
  });
  // svelte-ignore state_referenced_locally
  const key = `account:${account?.id ?? (deposits ? "new" : "new-with-payments")}`;
  // svelte-ignore state_referenced_locally
  const form = draft(key, fields(account));
  let open = $state(true);

  // A new one starts in the main currency.
  $effect(() => {
    if (account) return;
    ipc.financeQuery("money_settings").then(({ currency }) => {
      if (currency && !form.changed) form.reset(fields(undefined, currency));
    }, () => {});
  });

  const now = live(async () => account && (await ipc.financeQuery("accounts")).accounts.find((a) => a.id === account.id), "finance");
  const card = $derived(form.value.type === "credit");
  const deposit = $derived(form.value.type === "investment");
  /** Its balance is typed here only when it is added; later in "Change balance". */
  const balances = $derived(!(deposit && account));
  const fixed = $derived(deposit ? (account?.balanceDate ? "a balance is typed in it" : account?.inUse && "the account is in use") : account?.inUse && "the account has payments");
  // A card shows what is owed as a number above 0; it is stored below 0.
  const sign = $derived(card ? -1 : 1);
  const typed = $derived(balances && form.value.balance.trim() ? parseAmount(form.value.balance, form.value.currency || "USD") : null);
  const bad = $derived(balances && !!form.value.balance.trim() && typed === null);
  /** Without a balance the day says nothing. */
  const late = $derived(!!form.value.balance.trim() && form.value.date > today());
  const canSave = $derived(!!form.value.name.trim() && !!form.value.currency && !bad && (typed === null || (isDay(form.value.date) && form.value.date <= today())));

  const expected = live(async () => {
    const { date } = form.value;
    if (!account || typed === null || !isDay(date) || date > today()) return null;
    const { accounts } = await ipc.financeQuery("accounts", { on: date });
    return accounts.find((a) => a.id === account.id) ?? null;
  }, "finance");
  const show = (value: number) => amount(value * sign, form.value.currency);
  const difference = $derived.by(() => {
    const was = expected.data;
    if (!was || typed === null || was.balanceDate === null) return null;
    return was.balance === typed * sign ? "This is what zanto has, too." : `zanto expected ${show(was.balance)}, you typed ${show(typed * sign)}. Your number is used.`;
  });

  async function save() {
    const { name, type, currency, date } = form.value;
    const balance = typed === null ? undefined : { amount: typed * sign, date };
    const args = { name: name.trim(), type, currency, ...(balance && { balance }) };
    const { id } = await act("save_account", account ? { id: account.id, ...args } : args, account ? `Saved ${args.name}` : `Added ${args.name}`);
    clearDraft(key);
    onsaved?.(id);
  }
  async function leave(name: "close_account" | "delete_account") {
    const stays = deposit ? "Its balance is 0 as of today." : "Its payments and its balance still count.";
    const text = name === "close_account" ? `Closed ${account!.name}. ${stays}` : `Deleted ${account!.name}`;
    if (await tryAct(name, { id: account!.id }, text)) {
      clearDraft(key);
      open = false;
    }
  }
</script>

<Sheet
  bind:open
  title={title ?? (account ? "Account" : "Add an account")}
  changed={form.changed}
  {canSave}
  saveLabel={account ? "Save" : "Add"}
  onsave={save}
  ondiscard={() => clearDraft(key)}
  more={account && !account.closed ? leaving : undefined}
>
  <div class="space-y-4">
    {#if now.data && form.isOld(fields(now.data))}
      <Line warn>
        This was changed meanwhile.
        {#snippet actions()}<Button variant="outline" size="sm" onclick={() => form.reset(fields(now.data))}>Load the new version</Button>{/snippet}
      </Line>
    {/if}
    <Field label="Name"><Input bind:value={form.value.name} autocomplete="off" placeholder={deposit ? "For example Fixed deposit" : "For example My bank"} /></Field>
    <Field label="Kind" hint={account && deposit ? "This kind can't be changed." : undefined}>
      <Select bind:value={form.value.type} disabled={!!account && deposit}>
        {#each Object.entries(ACCOUNT_TYPES) as [value, label] (value)}
          {#if account ? (value === "investment") === (account.type === "investment") : deposits || value !== "investment"}<option {value}>{label}</option>{/if}
        {/each}
      </Select>
    </Field>
    <Field label="Currency" hint={fixed ? `This can't change, because ${fixed}.` : undefined}>
      <Select bind:value={form.value.currency} disabled={!!fixed}>
        {#if !form.value.currency}<option value="" disabled>Choose a currency</option>{/if}
        {#each CURRENCIES as c (c.code)}<option value={c.code}>{c.code} · {c.name}</option>{/each}
      </Select>
    </Field>

    {#if deposit}
      {#if !account}
        <div class="grid grid-cols-2 gap-3">
          <Field label="What it is worth" error={bad && AMOUNT_HINT}>
            <Input bind:value={form.value.balance} inputmode="decimal" autocomplete="off" class="text-right tabular-nums" />
          </Field>
          <Field label="On" error={late && "This day is still to come."}>
            <Input type="date" max={today()} bind:value={form.value.date} />
          </Field>
        </div>
        <p class="text-xs text-muted-foreground">Your bank or broker shows it. You can leave this empty and type it later.</p>
      {:else if !account.closed}
        <p class="text-muted-foreground">Closing it sets its balance to 0 today.</p>
      {/if}
    {:else}
    <fieldset class="space-y-3 rounded-lg border px-3 pt-1 pb-3">
      <legend class="px-1 font-medium">{card ? "What you owe" : "What is in it"}</legend>
      <p class="text-xs text-muted-foreground">
        {#if account?.balanceDate}
          zanto counts from your balance on {day(account.balanceDate)}. Type a new one only if something is wrong.
        {:else}
          Your bank shows it online. Use the booked balance, without pending payments. You can leave this empty: a statement usually has it.
        {/if}
      </p>
      <div class="grid grid-cols-2 gap-3">
        <Field label={card ? "You owe" : "Balance"} error={bad && AMOUNT_HINT}>
          <Input bind:value={form.value.balance} inputmode="decimal" autocomplete="off" class="text-right tabular-nums" />
        </Field>
        <Field label="On" error={late && "This day is still to come."}>
          <Input type="date" max={today()} bind:value={form.value.date} />
        </Field>
      </div>
      {#if difference}<p role="status">{difference}</p>{/if}
    </fieldset>
    {/if}
  </div>
</Sheet>

{#snippet leaving()}
  {#if deposit}
    <Button variant="outline" onclick={() => leave("close_account")}>Close account</Button>
    {#if !account!.inUse}<Button variant="destructive" onclick={() => leave("delete_account")}>Delete</Button>{/if}
  {:else if account!.inUse}
    <Button variant="outline" onclick={() => leave("close_account")}>Close account</Button>
  {:else}
    <Button variant="destructive" onclick={() => leave("delete_account")}>Delete</Button>
  {/if}
{/snippet}
