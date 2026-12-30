<script lang="ts">
  import EmptyState from "$lib/components/EmptyState.svelte";
  import Loaded from "$lib/components/Loaded.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { amount, day, month as monthName } from "$lib/format";
  import { ipc, type Account, type Budget, type Goal } from "$lib/ipc";
  import { draft } from "$lib/stores/drafts.svelte";
  import { live } from "$lib/stores/live.svelte";
  import { usePlace, type Page } from "$lib/stores/nav.svelte";
  import Plus from "@lucide/svelte/icons/plus";
  import Target from "@lucide/svelte/icons/target";
  import AccountSheet from "./parts/AccountSheet.svelte";
  import { tryAct } from "./parts/act";
  import BalanceSheet from "./parts/BalanceSheet.svelte";
  import Bar from "./parts/Bar.svelte";
  import Block from "./parts/Block.svelte";
  import BudgetSheet from "./parts/BudgetSheet.svelte";
  import { daysOf, today } from "./parts/days";
  import GoalSheet from "./parts/GoalSheet.svelte";
  import { holdFocus } from "./parts/holdFocus";
  import Line from "./parts/Line.svelte";
  import { AMOUNT_HINT, amountText, parseAmount } from "./parts/money";
  import MonthPicker from "./parts/MonthPicker.svelte";
  import More from "./parts/More.svelte";
  import PageMenu from "./parts/PageMenu.svelte";
  import Quality from "./parts/Quality.svelte";
  import Rows from "./parts/Rows.svelte";
  import { steady } from "./parts/steady";
  import { budgetState, hasPayments } from "./parts/words";

  const nav = usePlace();
  let { page }: { page: Extract<Page, { kind: "budgets" }> } = $props();

  const thisMonth = today().slice(0, 7);
  const month = $derived(page.month ?? thisMonth);
  const data = live(async () => {
    const asked = month;
    const [budgets, { goals }, { categories }, { accounts }, { months, currencies }, settings] = await Promise.all([
      ipc.financeQuery("budgets", { month: asked }), ipc.financeQuery("goals"), ipc.financeQuery("categories"), ipc.financeQuery("accounts"),
      ipc.financeQuery("overview", {}), ipc.financeQuery("money_settings"),
    ]);
    const currency = settings.currency ?? currencies[0];
    // Also closed accounts, and the currencies that only deposits have: no amount stands without its own.
    const several = new Set([currency, ...accounts.map((a) => a.currency), ...budgets.budgets.map((b) => b.currency)]).size > 1;
    return { ...budgets, month: asked, goals, categories, accounts: accounts.filter((a) => !a.closed), allAccounts: accounts, months, several, currency };
  }, "finance");
  const several = $derived(data.data?.several ?? false);
  const money = (value: number, currency: string) => amount(value, currency, { code: several });

  type Open = { kind: "budget"; category?: string; limit?: number } | { kind: "goal"; goal?: Goal } | { kind: "balance"; account: Account };
  let sheet = $state.raw<Open | null>(null);

  const rows = (b: Budget) =>
    nav.go({ kind: "transactions", filter: { ...daysOf(data.data!.month), ...(several && { currency: b.currency }), counts: "spending", categories: [b.category] } });

  // ── The limit, changed in its place ──
  const NONE = { id: null as number | null, text: "" };
  const editing = draft("budget:limit", NONE);
  const stop = () => editing.reset(NONE);
  // What was typed before the page was left doesn't take the focus.
  let fresh = false;
  async function saveLimit(e: Event, b: Budget) {
    e.preventDefault();
    const limit = parseAmount(editing.value.text, b.currency);
    if (!limit || limit < 0) return;
    if (limit === b.limit || (await tryAct("save_budget", { category: b.category, currency: b.currency, limit }, `Budget for ${b.category} changed`))) stop();
  }
  function focus(el: HTMLElement) {
    if (fresh) el.querySelector("input")?.select();
    fresh = false;
  }

  /** For a goal whose account has no known balance. Also a closed account can be the one. */
  const typeBalance = (id: number) => (sheet = { kind: "balance", account: data.data!.allAccounts.find((a) => a.id === id)! });

  const PROBLEM = { no_account: "Choose the account this goal is about.", not_counted: "Only one goal per account counts. Delete this one, or choose another account." };
</script>

<PageHeader title="Budgets">
  {#snippet action()}
    <div class="flex items-center gap-2">
      <Button disabled={!data.data} onclick={() => (sheet = { kind: "budget" })}>Add a budget</Button>
      <PageMenu />
    </div>
  {/snippet}
  {#if data.data?.budgets.length}
    <div class="-ml-2"><MonthPicker month={data.data.month} months={data.data.months} onpick={(m) => nav.go({ kind: "budgets", ...(m && m !== thisMonth && { month: m }) })} /></div>
  {/if}
</PageHeader>

<Loaded from={data}>
  {#snippet loading()}<Rows count={5} height="h-14" />{/snippet}
  {#snippet children({ month, budgets, suggestions, goals, accounts, currency, quality })}
    <div class="space-y-6">
      {#if budgets.length}
        <Quality {quality} {accounts} />
        <section aria-label="Budgets in {monthName(month)}" class="rounded-xl border bg-card">
          <ul use:steady class="divide-y">
            {#each budgets as b (b.id)}
              {@const state = budgetState(b)}
              {@const typed = editing.value.id === b.id ? parseAmount(editing.value.text, b.currency) : null}
              <li class="space-y-2 px-4 py-3">
                <div class="flex items-center gap-3">
                  <span class="min-w-0 flex-1 truncate font-medium" title={b.category}>{b.category}</span>
                  {#if state.word}<span class="text-xs font-medium {state.text}">{state.tone === "over" ? `${money(-b.left, b.currency)} over` : `Almost used, ${money(b.left, b.currency)} left`}</span>
                  {:else}<span class="text-xs text-muted-foreground">{money(b.left, b.currency)} left</span>{/if}
                  <More
                    small
                    label="More for {b.category}"
                    items={[
                      { label: "Change the amount", onselect: () => ((fresh = true), (editing.value = { id: b.id, text: amountText(b.limit, b.currency) })) },
                      { label: "Remove budget", destructive: true, onselect: () => tryAct("delete_budget", { id: b.id }, `Removed the budget for ${b.category}`) },
                    ]}
                  />
                </div>
                <Bar share={b.spent / b.limit} tone={state.tone} />
                {#if editing.value.id === b.id}
                  <form use:focus class="flex flex-wrap items-center gap-2" onsubmit={(e) => saveLimit(e, b)}>
                    <label class="flex items-center gap-2">At most <Input class="w-28 text-right tabular-nums" inputmode="decimal" autocomplete="off" aria-label="At most in a month for {b.category}" bind:value={editing.value.text} onkeydown={(e) => { if (e.key === "Escape") stop(); }} /></label>
                    <Button type="submit" size="sm" disabled={!typed || typed < 0}>Save</Button>
                    <Button variant="ghost" size="sm" onclick={stop}>Cancel</Button>
                    {#if editing.value.text.trim() && !typed}<span role="alert" class="text-xs text-destructive-soft-foreground">{AMOUNT_HINT}</span>{/if}
                  </form>
                {:else}
                  <button type="button" class="rounded-sm text-muted-foreground tabular-nums outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring" title="Show these payments" aria-label="{b.category}: {money(b.spent, b.currency)} of {money(b.limit, b.currency)}, show the payments" onclick={() => rows(b)}>
                    <span class="text-foreground">{money(b.spent, b.currency)}</span> of {money(b.limit, b.currency)}
                  </button>
                {/if}
              </li>
            {/each}
          </ul>
        </section>
      {:else}
        <EmptyState icon={Target} text="Set how much you want to spend on something in a month. zanto shows what is left." />
      {/if}

      {#if suggestions.length}
        <section aria-label="Suggestions" class="space-y-2">
          <p class="text-muted-foreground">What you spent on average in the last 3 months. Take one as a budget:</p>
          <div class="flex flex-wrap gap-2">
            {#each suggestions.slice(0, 4) as s (s.category + s.currency)}
              <Button variant="outline" size="sm" class="max-w-full" onclick={() => (sheet = { kind: "budget", category: s.category, limit: s.amount })}><Plus /> <span class="truncate">{s.category}</span> <span class="tabular-nums">{money(s.amount, s.currency)}</span></Button>
            {/each}
          </div>
        </section>
      {/if}

      <Block title="Goals">
        {#snippet action()}
          {#if accounts.length}<Button variant="outline" size="sm" onclick={() => (sheet = { kind: "goal" })}>Add a goal</Button>{/if}
        {/snippet}
        {#if goals.length}
          <ul use:steady class="-my-3 divide-y">
            {#each goals as g (g.id)}
              {@const share = g.reached !== null && g.target ? g.reached / g.target : 0}
              <li use:holdFocus class="space-y-2 py-4">
                <div class="flex items-center gap-3">
                  <div class="min-w-0 flex-1">
                    <div class="truncate font-medium" title={g.name}>{g.name}</div>
                    {#if g.accountId !== null}
                      <button type="button" class="max-w-full truncate rounded-sm text-xs text-muted-foreground outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring" onclick={() => nav.go({ kind: "accounts", accountId: g.accountId! })}>{g.kind === "debt" ? "Debt in" : "Saved in"} {g.account}</button>
                    {/if}
                  </div>
                  {#if g.reached !== null}
                    <span class="text-xs {share >= 1 ? 'font-medium text-success-soft-foreground' : 'text-muted-foreground'}">{share >= 1 ? "Reached" : `${Math.floor(share * 100)} %`}</span>
                  {/if}
                  <More
                    small
                    label="More for {g.name}"
                    items={[
                      { label: "Change…", onselect: () => (sheet = { kind: "goal", goal: g }) },
                      { label: "Remove goal", destructive: true, onselect: () => tryAct("delete_goal", { id: g.id }, `Removed the goal "${g.name}"`) },
                    ]}
                  />
                </div>
                {#if g.problem}
                  <Line warn>{PROBLEM[g.problem]}</Line>
                {:else if g.reached === null}
                  <p class="text-muted-foreground tabular-nums">
                    {g.kind === "debt" ? "To pay off" : "To save"}: <span class="text-foreground">{money(g.target, g.currency)}</span>{g.targetDate ? ` by ${day(g.targetDate)}` : ""}.
                  </p>
                  <Line warn>
                    The balance of {g.account} is unknown. Type it to see how far you are.
                    {#snippet actions()}<Button variant="outline" size="sm" aria-label="Type the balance of {g.account}" onclick={() => typeBalance(g.accountId!)}>Type the balance</Button>{/snippet}
                  </Line>
                {:else}
                  <Bar {share} tone="good" />
                  <p class="text-muted-foreground tabular-nums">
                    <span class="text-foreground">{money(g.reached, g.currency)}</span>
                    {g.kind === "debt" ? "paid off" : "saved"} of {money(g.target, g.currency)}.
                    {#if g.monthly !== null && g.targetDate}Needs {money(g.monthly, g.currency)} a month until {monthName(g.targetDate.slice(0, 7))}.
                    {:else if share < 1 && g.targetDate && g.targetDate <= today()}{money(g.rest!, g.currency)} missing. The day was {day(g.targetDate)}.
                    {:else if share < 1}{money(g.rest!, g.currency)} to go.{/if}
                  </p>
                {/if}
              </li>
            {/each}
          </ul>
        {:else}
          <p class="text-muted-foreground">{accounts.length ? "Save up for something, or pay off a debt. zanto shows how far you are." : "For a goal, first add the account you save in."}</p>
        {/if}
      </Block>
    </div>
  {/snippet}
</Loaded>

{#key sheet}
  {#if sheet?.kind === "budget"}
    <BudgetSheet categories={data.data!.categories.filter((c) => c.type === "expense" && !data.data!.budgets.some((b) => b.category === c.name && b.currency === data.data!.currency))} currency={data.data!.currency} category={sheet.category} limit={sheet.limit} />
  {:else if sheet?.kind === "goal"}
    <GoalSheet goal={sheet.goal} goals={data.data!.goals} accounts={data.data!.accounts} />
  {:else if sheet?.kind === "balance"}
    {#if hasPayments(sheet.account)}<AccountSheet account={sheet.account} />{:else}<BalanceSheet account={sheet.account} />{/if}
  {/if}
{/key}
