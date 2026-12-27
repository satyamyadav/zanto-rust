<script lang="ts">
  import EmptyState from "$lib/components/EmptyState.svelte";
  import Loaded from "$lib/components/Loaded.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import Sheet from "$lib/components/Sheet.svelte";
  import { Button } from "$lib/components/ui/button";
  import { amount, day, month as monthName } from "$lib/format";
  import { ipc, type Subscription, type TxFilter } from "$lib/ipc";
  import { live } from "$lib/stores/live.svelte";
  import { nav, type Page } from "$lib/stores/nav.svelte";
  import { say } from "$lib/stores/toast.svelte";
  import ChartPie from "@lucide/svelte/icons/chart-pie";
  import ChevronRight from "@lucide/svelte/icons/chevron-right";
  import Eye from "@lucide/svelte/icons/eye";
  import EyeOff from "@lucide/svelte/icons/eye-off";
  import X from "@lucide/svelte/icons/x";
  import { tryAct } from "./parts/act";
  import Bar from "./parts/Bar.svelte";
  import Block from "./parts/Block.svelte";
    import { daysOf, plusDays, today } from "./parts/days";
  import { importFor } from "./parts/files.svelte";
  import Line from "./parts/Line.svelte";
  import MonthPicker from "./parts/MonthPicker.svelte";
  import MonthsChart from "./parts/MonthsChart.svelte";
  import PageMenu from "./parts/PageMenu.svelte";
  import Quality from "./parts/Quality.svelte";
  import Rows from "./parts/Rows.svelte";
  import Select from "./parts/Select.svelte";
  import { steady } from "./parts/steady";
  import { budgetState, NO_CATEGORY, notExact, some } from "./parts/words";

  let { page }: { page: Extract<Page, { kind: "overview" }> } = $props();

  const data = live(() => ipc.financeQuery("overview", { month: page.month, currency: page.currency }), "finance");
  const settings = live(ipc.getSettings, "settings");
  // Until the setting is known, nothing is shown that should be hidden.
  const hidden = $derived(settings.data?.hideAmounts ?? true);
  const o = $derived(data.data);
  const several = $derived((o?.currencies.length ?? 0) > 1);
  const empty = $derived(!!o && !o.latestMonth && !o.accounts.some((a) => a.inUse) && o.currencies.length === 1);

  const money = (value: number, currency = o!.currency) => (hidden ? "•••" : amount(value, currency, { code: several }));
  /** The four large ones: their currency is written small. */
  const figure = (value: number, plus = false) => (hidden ? "•••" : amount(value, o!.currency, { plus }));
  /** The payments behind a number of this month. */
  const rows = (more: TxFilter, month = o!.month) =>
    nav.go({ kind: "transactions", filter: { ...daysOf(month), ...(several && { currency: o!.currency }), ...more } });
  const go = (month: string | null, currency = o!.currency) =>
    nav.go({ kind: "overview", ...(month && month !== o!.thisMonth && { month }), ...(currency !== o!.currencies[0] && { currency }) });

  async function look(change: Parameters<typeof ipc.setLook>[0]) {
    await ipc.setLook(change).catch((e) => say(String(e)));
  }

  // ── What needs the user: at most three lines, the most important first ──
  type Todo = { key: string; text: string; button: string; go: () => unknown; off?: () => unknown; warn?: boolean };
  const todos = $derived.by(() => {
    if (!o) return [];
    const { heldStatements: held, matchesWaiting: pairs } = o.quality;
    const list: Todo[] = [];
    if (held) list.push({ key: "held", warn: true, text: `${some(held, "statement")} ${held === 1 ? "is" : "are"} not counted yet, because the balance doesn't add up.`, button: "Check", go: () => nav.go({ kind: "import" }) });
    if (pairs) list.push({ key: "pairs", warn: true, text: `${some(pairs, "pair")} of payments may belong together. Both sides count until you decide.`, button: "Decide", go: () => nav.go({ kind: "import" }) });
    for (const a of o.accounts) {
      if (a.question) list.push({ key: `balance${a.id}`, warn: true, text: `${a.name}: your balance and your statement say different things.`, button: "Compare", go: () => nav.go({ kind: "accounts", accountId: a.id }) });
    }
    if (o.uncategorized) list.push({ key: "sort", text: `${some(o.uncategorized, "payment")} without a category.`, button: "Sort by shop", go: () => nav.go({ kind: "categories", section: "shops" }) });
    const s = settings.data;
    if (o.latestMonth && s?.remindBackup && (!s.lastBackup || s.lastBackup.slice(0, 10) < plusDays(today(), -30))) {
      list.push({
        key: "backup",
        text: s.lastBackup ? `Your last backup is from ${day(s.lastBackup)}.` : "You have no backup of your data yet.",
        button: "Back up", go: () => nav.go({ kind: "settings", section: "data" }), off: () => look({ remindBackup: false }),
      });
    }
    return list.slice(0, 3);
  });

  const showSubscription = (s: Subscription) => nav.go({ kind: "transactions", filter: { text: s.shop, min: s.min, max: s.max, ...(several && { currency: s.currency }) } });

  let explain = $state(false);
  let allSubscriptions = $state(false);
  /** What a statement would bring that isn't there yet. */
  const missing = (end: string) => monthName(plusDays(end, 1).slice(0, 7));

  // The months before the first payment say nothing.
  const months = $derived(o ? o.byMonth.slice(Math.max(0, o.byMonth.findIndex((m) => m.income || m.spent))) : []);
  const parts = $derived([
    ...(o?.categories ?? []).map((c) => ({ name: c.category ?? NO_CATEGORY, amount: c.amount, categories: [c.category] })),
    ...(o?.others ? [{ name: `All others (${o.others.categories.length})`, amount: o.others.amount, categories: o.others.categories }] : []),
  ]);
  const most = $derived(Math.max(1, ...parts.map((p) => p.amount)));
  const link = "rounded-md text-left outline-none focus-visible:ring-2 focus-visible:ring-ring";
</script>

{#snippet number(label: string, value: string, note: string, onclick: () => unknown, title: string, after = "")}
  <button type="button" class="flex min-w-0 flex-col items-start justify-start rounded-xl border bg-card p-4 text-left outline-none hover:border-ring focus-visible:ring-2 focus-visible:ring-ring" {title} {onclick}>
    <span class="flex w-full items-center justify-between text-muted-foreground">{label}<ChevronRight class="size-4 shrink-0" /></span>
    <span class="mt-1 w-full font-display text-xl wrap-anywhere font-semibold tabular-nums @4xl:text-2xl">{value}{#if several && !hidden}{" "}<span class="text-xs">{o!.currency}</span>{/if}{after}</span>
    <span class="mt-1 block text-xs text-muted-foreground">{note}</span>
  </button>
{/snippet}

{#snippet noNumber(label: string, text: string, button: string, onclick: () => unknown)}
  <div class="min-w-0 rounded-xl border border-dashed p-4">
    <div class="text-muted-foreground">{label}</div>
    <p class="mt-1 text-xs">{text}</p>
    <Button variant="outline" size="sm" class="mt-2 h-auto max-w-full py-1 whitespace-normal" {onclick}>{button}</Button>
  </div>
{/snippet}

{#snippet sum(label: string, value: string, doubt: string)}
  <div class="flex justify-between gap-3">
    <dt>{label}{#if doubt}<span class="block text-xs font-normal text-warning-soft-foreground">{doubt}</span>{/if}</dt>
    <dd class="whitespace-nowrap tabular-nums">{value}</dd>
  </div>
{/snippet}

{#snippet to(text: string, page: Page)}
  <Button variant="ghost" size="sm" onclick={() => nav.go(page)}>{text}</Button>
{/snippet}

<PageHeader title="Overview">
  {#snippet action()}
    <div class="flex items-center gap-2">
      {#if o && !empty}
        <Button onclick={() => importFor()}>Import a statement</Button>
      {/if}
      <PageMenu />
    </div>
  {/snippet}
  {#if o && !empty}
    <div class="flex flex-wrap items-center gap-2">
      <div class="-ml-2"><MonthPicker month={o.month} months={o.months} onpick={(m) => go(m)} /></div>
      <div class="flex items-center gap-2">
        {#if several}
          <Select
            aria-label="Currency"
            class="w-auto"
            bind:value={() => o.currency, () => {}}
            onchange={(e) => {
              const chosen = e.currentTarget.value;
              // As in the month picker: the name of what is on the page.
              e.currentTarget.value = o.currency;
              go(o.month, chosen);
            }}
          >
            {#each o.currencies as c (c)}<option value={c}>{c}</option>{/each}
          </Select>
        {/if}
        <Button variant="ghost" size="icon" aria-pressed={hidden} aria-label="Hide amounts" title={hidden ? "Show amounts" : "Hide amounts"} onclick={() => look({ hideAmounts: !hidden })}>
          {#if hidden}<EyeOff />{:else}<Eye />{/if}
        </Button>
      </div>
    </div>
  {/if}
</PageHeader>

<Loaded from={data}>
  {#snippet loading()}
    <div class="space-y-6">
      <div class="grid grid-cols-2 gap-3 @2xl:grid-cols-4">{#each { length: 4 } as _}<div class="h-24 animate-pulse rounded-xl bg-muted"></div>{/each}</div>
      <Rows count={2} height="h-56" />
    </div>
  {/snippet}
  {#snippet children(o)}
    {#if empty}
      <EmptyState icon={ChartPie} text="Here you see what came in, what went out, and where it went. Import a statement to begin.">
        <div class="flex flex-wrap justify-center gap-2">
          <Button onclick={() => importFor()}>Import a statement</Button>
          {#if !o.accounts.length}<Button variant="ghost" onclick={() => nav.go({ kind: "first_start" })}>Set up step by step</Button>{/if}
        </div>
      </EmptyState>
    {:else}
      <div class="space-y-4">
        {#if todos.length}
          <section use:steady aria-label="Needs your attention" class="space-y-2">
            {#each todos as t (t.key)}
              <Line warn={t.warn}>
                {t.text}
                {#snippet actions()}
                  <Button variant="outline" size="sm" onclick={t.go}>{t.button}</Button>
                  {#if t.off}<Button variant="ghost" size="icon-sm" aria-label="Don't remind me" title="Don't remind me" onclick={t.off}><X /></Button>{/if}
                {/snippet}
              </Line>
            {/each}
          </section>
        {/if}
        {#each o.accounts.filter((a) => a.importDue) as a (a.id)}
          {@const { end } = a.lastStatement!}
          <Line>
            {a.name}: your statements end on {day(end)}.
            {#snippet actions()}<Button variant="outline" size="sm" onclick={() => importFor(a.id)}>Import {missing(end)}</Button>{/snippet}
          </Line>
        {/each}

        {#if !o.count && o.latestMonth && o.latestMonth !== o.month}
          {@const latest = o.latestMonth}
          <Line>
            Nothing in {monthName(o.month)} yet. Your latest payments are from {monthName(latest)}.
            {#snippet actions()}<Button variant="outline" size="sm" onclick={() => go(latest)}>Show {monthName(latest)}</Button>{/snippet}
          </Line>
        {/if}

        <section aria-label="Numbers of {monthName(o.month)}" class={["grid grid-cols-2 gap-3", o.leftToSpend ? "@2xl:grid-cols-4" : "@2xl:grid-cols-3"]}>
          {@render number("Spent", figure(o.spent), "What you paid, less what came back", () => rows({ counts: "spending" }), "Show these payments")}
          {@render number("Income", figure(o.income), "Without transfers and refunds", () => rows({ counts: "income" }), "Show these payments")}
          {@render number("Income − spent", figure(o.net, true), o.net < 0 ? "You spent more than came in" : "What stayed with you", () => rows({ counts: "both" }), "Show these payments")}
          {#if o.leftToSpend?.state === "ok"}
            {@const left = o.leftToSpend.amount}
            {@render number("Left to spend", figure(Math.abs(left)), "Not your bank balance. How is this calculated?", () => (explain = true), "Show the calculation", left < 0 ? " over" : "")}
          {:else if o.leftToSpend?.state === "no_income"}
            {@render noNumber("Left to spend", "Tell zanto your monthly income to see what is left.", "Type your income", () => nav.go({ kind: "settings", section: "money" }))}
          {:else if o.leftToSpend}
            {@render noNumber("Left to spend", "Some of your accounts are not up to date.", `Import ${monthName(o.month)} to see what is left`, () => importFor())}
          {/if}
        </section>
        <!-- The first two are lines above already. -->
        <Quality quality={{ ...o.quality, heldStatements: 0, matchesWaiting: 0 }} />

        <div class="grid items-start gap-4 *:min-w-0 @xl:grid-cols-2">
          <div class="space-y-4">
            {#if months.length > 1}
              <MonthsChart {months} month={o.month} running={o.month === o.thisMonth} show={(v) => money(v)} onpick={(m) => go(m)} onrows={(m, counts) => rows({ counts }, m)} />
            {/if}

            {#if parts.length}
              <Block title="Where it went">
                {#snippet action()}{@render to("Categories", { kind: "categories" })}{/snippet}
                <ul class="-mx-2">
                  {#each parts as p, i (i)}
                    <li>
                      <button type="button" class="{link} block w-full px-2 py-1.5 hover:bg-muted" title="Show these payments" onclick={() => rows({ counts: "spending", categories: p.categories })}>
                        <span class="mb-1 flex justify-between gap-3"><span class="truncate">{p.name}</span><span class="tabular-nums">{money(p.amount)}</span></span>
                        <Bar share={p.amount / most} />
                      </button>
                    </li>
                  {/each}
                </ul>
              </Block>
            {/if}

            {#if o.budgets.length}
              <Block title="Budgets">
                {#snippet action()}{@render to("All budgets", { kind: "budgets", ...(o.month !== o.thisMonth && { month: o.month }) })}{/snippet}
                <ul class="-mx-2">
                  {#each o.budgets as b (b.id)}
                    {@const state = budgetState(b)}
                    <li>
                      <button type="button" class="{link} block w-full px-2 py-1.5 hover:bg-muted" title="Show these payments" onclick={() => rows({ counts: "spending", categories: [b.category] })}>
                        <span class="mb-1 flex flex-wrap justify-between gap-x-3">
                          <span class="max-w-full truncate">{b.category}</span>
                          <span class="text-muted-foreground tabular-nums">{money(b.spent)} of {money(b.limit)}{#if state.word}<span class={["ml-2 font-medium", state.text]}>{state.tone === "over" ? `${money(-b.left)} over` : state.word}</span>{/if}</span>
                        </span>
                        <Bar share={b.spent / b.limit} tone={state.tone} />
                      </button>
                    </li>
                  {/each}
                </ul>
              </Block>
            {/if}

          </div>
          <div class="space-y-4">
            {#if o.subscriptions.length}
              {@const list = allSubscriptions ? o.subscriptions : o.subscriptions.slice(0, 5)}
              <Block title="Subscriptions and monthly bills">
                <p class="mb-2 text-muted-foreground">Together about {money(o.subscriptionsTotal)} a month.</p>
                <ul use:steady class="-mx-2">
                  {#each list as s (s.id)}
                    <li class="flex items-center gap-1">
                      <button type="button" class="{link} flex min-w-0 flex-1 items-start justify-between gap-3 px-2 py-1.5 hover:bg-muted" title="Show these payments" onclick={() => showSubscription(s)}>
                        <span class="min-w-0"><span class="block truncate">{s.name}</span><span class="block text-xs text-muted-foreground">Next around {day(s.nextDate)}</span></span>
                        <span class="tabular-nums">{money(s.amount, s.currency)}</span>
                      </button>
                      <Button variant="ghost" size="icon-sm" aria-label="Not a subscription: {s.name}, {money(s.amount, s.currency)}" title="Not a subscription" onclick={() => tryAct("dismiss", { kind: "recurring", key: s.id }, `${s.name} is no longer listed as a subscription`)}><X /></Button>
                    </li>
                  {/each}
                </ul>
                {#if o.subscriptions.length > 5}
                  <Button variant="ghost" size="sm" class="mt-1" onclick={() => (allSubscriptions = !allSubscriptions)}>{allSubscriptions ? "Show fewer" : `Show all ${o.subscriptions.length}`}</Button>
                {/if}
              </Block>
            {/if}

            {#if o.accounts.length}
              <Block title="Accounts">
                {#snippet action()}{@render to("All accounts", { kind: "accounts" })}{/snippet}
                <ul class="-mx-2">
                  {#each o.accounts.filter((a) => !a.closed || a.balance) as a (a.id)}
                    <li>
                      <button type="button" class="{link} flex w-full items-start justify-between gap-3 px-2 py-1.5 hover:bg-muted" onclick={() => nav.go({ kind: "accounts", accountId: a.id })}>
                        <span class="min-w-0">
                          <span class="block truncate">{a.name}</span>
                          <span class="block text-xs text-muted-foreground">{a.closed ? "Closed" : a.balanceDate === null ? "Only the payments, the balance is unknown" : a.asOf ? `As of ${day(a.asOf)}` : "No payments yet"}</span>
                        </span>
                        <span class="shrink-0 text-right tabular-nums">{a.type === "credit" && a.balance < 0 ? `You owe ${money(-a.balance, a.currency)}` : money(a.balance, a.currency)}</span>
                      </button>
                    </li>
                  {/each}
                </ul>
                <dl class="mt-2 space-y-1 border-t pt-3 font-medium">
                  {#each o.totals as t (t.currency)}
                    {@render sum(several ? `Together in ${t.currency}` : "Together", money(t.amount, t.currency), notExact(o.accounts, t.currency))}
                  {/each}
                  {#if o.combined}
                    {@render sum("Everything, at your rates", money(o.combined.amount, o.combined.currency), notExact(o.accounts))}
                  {/if}
                </dl>
              </Block>
            {/if}
          </div>
        </div>
      </div>
    {/if}
  {/snippet}
</Loaded>

<Sheet bind:open={explain} title="How is this calculated?">
  {#if o?.leftToSpend?.state === "ok"}
    {@const l = o.leftToSpend}
    {#snippet step(label: string, value: string, note: string, onclick: () => unknown)}
      <li>
        <button type="button" class="{link} flex w-full items-start justify-between gap-3 px-2 py-2.5 hover:bg-muted" onclick={() => ((explain = false), onclick())}>
          <span><span class="block">{label}</span><span class="block text-xs text-muted-foreground">{note}</span></span>
          <span class="whitespace-nowrap tabular-nums">{value}</span>
        </button>
      </li>
    {/snippet}
    <ul class="-mx-2 divide-y">
      {@render step("Your monthly income", money(l.income), "The number you typed in Settings", () => nav.go({ kind: "settings", section: "money" }))}
      {@render step("Spent this month", money(-l.spent), "Every payment so far", () => rows({ counts: "spending" }))}
      {@render step("Left in your budgets", money(-l.budgets), "Kept for what you still plan to spend", () => nav.go({ kind: "budgets" }))}
      {@render step("Bills still to come", money(-l.subscriptions), "Subscriptions due this month, without a budget of their own", () => (allSubscriptions = true))}
    </ul>
    <div class="mt-2 flex justify-between gap-3 border-t pt-3 text-base font-semibold"><span>Left to spend</span><span class="tabular-nums">{money(l.amount)}</span></div>
    <p class="mt-4 text-muted-foreground">This is not your bank balance. It tells you how much is free this month after everything you have planned.</p>
  {/if}
</Sheet>
