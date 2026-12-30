<script lang="ts">
  import { tick } from "svelte";
  import EmptyState from "$lib/components/EmptyState.svelte";
  import Loaded from "$lib/components/Loaded.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { amount, day } from "$lib/format";
  import { ipc, type Account } from "$lib/ipc";
  import { live } from "$lib/stores/live.svelte";
  import { usePlace, type Page } from "$lib/stores/nav.svelte";
  import Landmark from "@lucide/svelte/icons/landmark";
  import AccountSheet from "./parts/AccountSheet.svelte";
  import BalanceSheet from "./parts/BalanceSheet.svelte";
  import { tryAct } from "./parts/act";
  import BalanceQuestion from "./parts/BalanceQuestion.svelte";
  import Block from "./parts/Block.svelte";
  import { importFor } from "./parts/files.svelte";
  import { holdFocus } from "./parts/holdFocus";
  import Line from "./parts/Line.svelte";
  import More from "./parts/More.svelte";
  import PageMenu from "./parts/PageMenu.svelte";
  import Quality from "./parts/Quality.svelte";
  import Rows from "./parts/Rows.svelte";
  import { parseNumber } from "./parts/money";
  import { steady } from "./parts/steady";
  import { ACCOUNT_TYPES, hasPayments, notExact, oldBalances, some } from "./parts/words";

  const nav = usePlace();
  let { page }: { page: Extract<Page, { kind: "accounts" }> } = $props();

  const data = live(async () => {
    const [accounts, { currencies }] = await Promise.all([ipc.financeQuery("accounts"), ipc.financeQuery("overview", {})]);
    return { ...accounts, main: currencies[0] };
  }, "finance");
  const several = $derived((data.data?.totals.length ?? 0) > 1);
  const money = (value: number, currency: string) => amount(value, currency, { code: several });

  /** `balance`: only the balance of a deposit or investment. */
  let sheet = $state.raw<{ account?: Account; balance?: boolean } | null>(null);
  /** The day its payments are shown from. Without one since then, all are shown. */
  const from = (a: Account) => (a.balanceDate && a.asOf && a.asOf >= a.balanceDate ? a.balanceDate : null);
  const rows = (a: Account) => nav.go({ kind: "transactions", filter: { accountIds: [a.id], ...(from(a) && { from: from(a)! }) } });

  /** All transfers of a deposit or investment. */
  const transfersOf = (a: Account) => nav.go({ kind: "transactions", filter: { accountIds: [a.id] } });

  /** The one the user came for is brought into view. */
  function show(el: HTMLElement, id: number) {
    $effect(() => {
      if (page.accountId === id) tick().then(() => el.scrollIntoView({ block: "nearest" }));
    });
  }

  const RATE = "Type a number above 0, for example 1.08.";
  const RATE_DIGITS = 10;
  const rateText = (rate: number) => new Intl.NumberFormat(undefined, { useGrouping: false, maximumFractionDigits: RATE_DIGITS }).format(rate);
  let badRate = $state<string | null>(null);
  async function saveRate(from: string, input: HTMLInputElement) {
    const text = input.value.trim();
    const rate = text ? parseNumber(text, RATE_DIGITS) : null;
    badRate = text && !(rate && rate > 0) ? from : null;
    if (!badRate) await tryAct("save_rate", { from, rate }, rate === null ? `Removed the rate of ${from}` : `Saved the rate of ${from}`);
  }
</script>

{#snippet card(a: Account)}
  {@const owed = a.type === "credit" && a.balance < 0}
  {@const showing = from(a) ? `show the payments from ${day(from(a)!)} on` : "show all payments"}
  <li
    use:show={a.id}
    use:holdFocus
    class={["min-w-0 space-y-3 rounded-xl border bg-card p-4", page.accountId === a.id && "ring-2 ring-ring", a.closed && "bg-transparent"]}
    aria-current={page.accountId === a.id ? "true" : undefined}
  >
    <div class="flex items-start justify-between gap-2">
      <div class="min-w-0">
        <h3 class="truncate text-base font-semibold" title={a.name}>{a.name}</h3>
        <p class="text-xs text-muted-foreground">{ACCOUNT_TYPES[a.type]}{a.asOf ? ` · as of ${day(a.asOf)}` : ""}</p>
      </div>
      {#if a.closed}
        <Button variant="outline" size="sm" aria-label="Reopen {a.name}" onclick={() => tryAct("reopen_account", { id: a.id }, `${a.name} is open again${hasPayments(a) ? "" : ". Type its balance if it isn't 0."}`)}>Reopen</Button>
      {:else}
        <More
          small
          label="More for {a.name}"
          items={hasPayments(a)
            ? [
                { label: "Change…", onselect: () => (sheet = { account: a }) },
                { label: "Import a statement", onselect: () => importFor(nav, a.id) },
                { label: "All payments", onselect: () => nav.go({ kind: "transactions", filter: { accountIds: [a.id] } }) },
              ]
            : [
                { label: "Change balance…", onselect: () => (sheet = { account: a, balance: true }) },
                { label: "Show transfers", onselect: () => transfersOf(a) },
                { label: "Change…", onselect: () => (sheet = { account: a }) },
              ]}
        />
      {/if}
    </div>
    {#if !hasPayments(a)}
      {#if a.balanceDate}
        <button type="button" class="max-w-full rounded-md text-left font-display text-xl font-semibold wrap-anywhere tabular-nums outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring" title="Change the balance" aria-label="{a.name}: {money(a.balance, a.currency)} as of {day(a.asOf!)}, change the balance" onclick={() => (sheet = { account: a, balance: true })}>
          {money(a.balance, a.currency)}
        </button>
        {#if a.transfers}
          <button type="button" class="block rounded-md text-left text-xs text-muted-foreground underline underline-offset-2 outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring" title="Show the transfers" onclick={() => transfersOf(a)}>
            Your balance on {day(a.balanceDate)}, and {some(a.transfers, "transfer")} after it
          </button>
        {/if}
      {:else}
        <Line warn>
          No balance yet.{a.transfers ? ` It has ${some(a.transfers, "transfer")}.` : ""}
          {#snippet actions()}<Button variant="outline" size="sm" aria-label="Type the balance of {a.name}" onclick={() => (sheet = { account: a, balance: true })}>Type the balance</Button>{/snippet}
        </Line>
      {/if}
    {:else}
    <div>
      <button type="button" class="rounded-md text-left font-display text-xl font-semibold tabular-nums outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring" title={showing} aria-label="{a.name}: {owed ? 'you owe ' : ''}{money(Math.abs(a.balance) * (owed || a.balance >= 0 ? 1 : -1), a.currency)}, {showing}" onclick={() => rows(a)}>
        {#if owed}<span class="text-sm font-normal text-muted-foreground">You owe</span>{/if}
        {money(owed ? -a.balance : a.balance, a.currency)}
      </button>
      {#if a.balanceDate}
        <p class="text-xs text-muted-foreground">Your balance on {day(a.balanceDate)}{from(a) ? ", and every payment after it" : ". No payment since"}</p>
      {/if}
    </div>
    {#if a.balanceDate === null}
      <Line warn>
        Only the payments added up. The real balance is unknown until you tell zanto what you {a.type === "credit" ? "owe" : "have"} today.
        {#snippet actions()}{#if !a.closed}<Button variant="outline" size="sm" aria-label="Type the balance of {a.name}" onclick={() => (sheet = { account: a })}>Type the balance</Button>{/if}{/snippet}
      </Line>
    {/if}
    <BalanceQuestion account={a} code={several} />
    {#if a.lastStatement}
      <p class="text-xs break-words text-muted-foreground">Last statement: {a.lastStatement.file}, until {day(a.lastStatement.end)}</p>
    {/if}
    {#if a.importDue}
      <Line>
        Newer statements are missing.
        {#snippet actions()}<Button variant="outline" size="sm" aria-label="Import for {a.name}" onclick={() => importFor(nav, a.id)}>Import</Button>{/snippet}
      </Line>
    {/if}
    {/if}
  </li>
{/snippet}

{#snippet doubt(text: string)}{#if text}<div class="text-xs break-words text-warning-soft-foreground">{text}</div>{/if}{/snippet}
{#snippet old(text: string)}{#if text}<div class="max-w-xs text-xs break-words text-muted-foreground">{text}</div>{/if}{/snippet}

<PageHeader title="Accounts">
  {#snippet action()}
    <div class="flex items-center gap-2">
      <Button onclick={() => (sheet = {})}>Add an account</Button>
      <PageMenu />
    </div>
  {/snippet}
</PageHeader>

<Loaded from={data}>
  {#snippet loading()}<Rows count={3} height="h-32" />{/snippet}
  {#snippet children({ accounts, totals, combined, rates, main, quality })}
    {@const open = accounts.filter((a) => !a.closed)}
    {@const closed = accounts.filter((a) => a.closed)}
    {#if accounts.length}
      <div class="space-y-6">
        <section aria-label="All accounts together" class="flex flex-wrap items-start gap-x-10 gap-y-3">
          {#each totals as t (t.currency)}
            <div>
              <div class="text-muted-foreground">{several ? `Together in ${t.currency}` : "Together"}</div>
              <div class="font-display text-2xl font-semibold tabular-nums">{money(t.amount, t.currency)}</div>
              {@render doubt(notExact(accounts, t.currency))}
              {@render old(oldBalances(accounts, t.currency))}
            </div>
          {/each}
          {#if combined}
            <div>
              <div class="text-muted-foreground">Everything, at your rates</div>
              <div class="font-display text-2xl font-semibold tabular-nums">{money(combined.amount, combined.currency)}</div>
              {@render doubt(notExact(accounts))}
              {@render old(oldBalances(accounts))}
            </div>
          {/if}
        </section>
        <Quality {quality} {accounts} />

        <ul use:steady class="grid gap-4 @2xl:grid-cols-2">
          {#each open as a (a.id)}{@render card(a)}{/each}
        </ul>

        {#if several}
          <Block title="Exchange rates">
            <p class="mb-3 text-muted-foreground">With a rate for each currency, zanto can add everything up in {main}. You type the rates, zanto doesn't look them up.</p>
            <ul class="space-y-2">
              {#each totals.filter((t) => t.currency !== main) as t (t.currency)}
                {@const rate = rates.find((r) => r.from === t.currency)}
                <li>
                  <label class="flex flex-wrap items-center gap-2">
                    1 {t.currency} =
                    <Input class="w-28 text-right tabular-nums" inputmode="decimal" autocomplete="off" aria-label="Rate of {t.currency} in {main}" value={rate ? rateText(rate.rate) : ""} onchange={(e) => saveRate(t.currency, e.currentTarget)} />
                    {main}
                    {#if rate}<span class="text-xs text-muted-foreground">typed on {day(rate.date)}</span>{/if}
                  </label>
                  {#if badRate === t.currency}<p role="alert" class="mt-1 text-xs text-destructive-soft-foreground">{RATE}</p>{/if}
                </li>
              {/each}
            </ul>
          </Block>
        {/if}

        {#if closed.length}
          <section aria-label="Closed accounts" class="space-y-3">
            <h2 class="text-base font-semibold">Closed</h2>
            <ul use:steady class="grid gap-4 @2xl:grid-cols-2">{#each closed as a (a.id)}{@render card(a)}{/each}</ul>
          </section>
        {/if}
      </div>
    {:else}
      <EmptyState icon={Landmark} text="Your bank accounts, cards and cash, with what is in them. Add the first one, then import its statements." />
    {/if}
  {/snippet}
</Loaded>

{#key sheet}
  {#if sheet?.balance}<BalanceSheet account={sheet.account!} />
  {:else if sheet}<AccountSheet account={sheet.account} deposits />{/if}
{/key}
