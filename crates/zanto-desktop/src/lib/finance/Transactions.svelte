<script lang="ts">
  import { untrack } from "svelte";
  import EmptyState from "$lib/components/EmptyState.svelte";
  import Loaded from "$lib/components/Loaded.svelte";
  import PageBar from "$lib/components/PageBar.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { amount, day, month as monthName } from "$lib/format";
  import { ipc, type Tx, type TxFilter } from "$lib/ipc";
  import { live } from "$lib/stores/live.svelte";
  import { usePlace, type Page } from "$lib/stores/nav.svelte";
  import { say } from "$lib/stores/toast.svelte";
  import ChevronLeft from "@lucide/svelte/icons/chevron-left";
  import ChevronRight from "@lucide/svelte/icons/chevron-right";
  import List from "@lucide/svelte/icons/list";
  import ListFilter from "@lucide/svelte/icons/list-filter";
  import Search from "@lucide/svelte/icons/search";
  import X from "@lucide/svelte/icons/x";
  import AccountSheet from "./parts/AccountSheet.svelte";
  import BalanceDueSheet from "./parts/BalanceDueSheet.svelte";
  import BalanceSheet from "./parts/BalanceSheet.svelte";
  import { categorize, deletePayments, MANY, tryAct } from "./parts/act";
  import CategorySelect from "./parts/CategorySelect.svelte";
  import { daysOf, isDay, monthOf } from "./parts/days";
  import Field from "./parts/Field.svelte";
  import MonthPicker from "./parts/MonthPicker.svelte";
  import PageMenu from "./parts/PageMenu.svelte";
  import PaymentSheet from "./parts/PaymentSheet.svelte";
  import PaymentTable from "./parts/PaymentTable.svelte";
  import Quality from "./parts/Quality.svelte";
  import Rows from "./parts/Rows.svelte";
  import Select from "./parts/Select.svelte";
  import TransferSheet from "./parts/TransferSheet.svelte";
  import { steady } from "./parts/steady";
  import { hasPayments, NO_CATEGORY, some } from "./parts/words";
  import { confirm } from "$lib/stores/confirm.svelte";

  const nav = usePlace();
  let { page }: { page: Extract<Page, { kind: "transactions" }> } = $props();
  const PART = 100;

  const filter = $derived(page.filter ?? {});
  const key = $derived(JSON.stringify(filter));
  /** Empty parts go, so that "no filter" is one thing. */
  function show(part: Partial<TxFilter>) {
    const next = Object.fromEntries(Object.entries({ ...filter, ...part }).filter(([, v]) => v !== undefined && v !== ""));
    nav.replace(Object.keys(next).length ? { kind: "transactions", filter: next } : { kind: "transactions" });
  }

  // ── The rows, one page at a time ──
  const part = $derived(page.part ?? 1);
  const asked = $derived(JSON.stringify([filter, part]));
  const data = live(async () => {
    const [mine, now] = [filter, asked];
    const ask = (part: number) => ipc.financeQuery("transactions", { filter: mine, offset: (part - 1) * PART, limit: PART });
    let shown = part;
    let answer = await ask(shown);
    const parts = Math.max(1, Math.ceil(answer.total / PART));
    // A change took the last page away.
    if (shown > parts) answer = await ask((shown = parts));
    // What a change took out of the list is no longer selected.
    if (chosen.key === JSON.stringify(mine) && chosen.ids.size) {
      const { rows } = parts > 1 ? await ipc.financeQuery("transactions", { filter: mine, offset: 0, limit: answer.total }) : answer;
      chosen = { ...chosen, ids: new Set(rows.map((r) => r.id).filter((id) => chosen.ids.has(id))) };
    }
    return { ...answer, part: shown, parts, asked: now, key: JSON.stringify(mine) };
  }, "finance");
  /** The rows belong to these filters and this page, not to the ones before. */
  const fits = $derived(data.data?.asked === asked);
  /** Rows of other filters. Those of another page stay after an error, with the way back. */
  const other = $derived(data.data?.key !== key);
  /** From the page asked for last, so that quick clicks count. */
  const step = (by: number) => turn(Math.min(Math.max(Math.min(part, data.data!.parts) + by, 1), data.data!.parts));
  const turn = (to: number) => nav.replace({ kind: "transactions", ...(page.filter && { filter: page.filter }), part: to });

  const lists = live(async () => {
    const [{ accounts }, { categories }, { months }] = await Promise.all([
      ipc.financeQuery("accounts"), ipc.financeQuery("categories"), ipc.financeQuery("overview", {}),
    ]);
    return { accounts, categories, months };
  }, "finance");
  const accounts = $derived(lists.data?.accounts ?? []);
  const categories = $derived(lists.data?.categories ?? []);
  const code = $derived(new Set(accounts.map((a) => a.currency)).size > 1);
  const file = live(async () => {
    const id = filter.statementId;
    return id === undefined ? null : (await ipc.financeQuery("statement", { id })).file;
  }, "finance");

  // ── Filters ──
  const month = $derived(monthOf(filter.from, filter.to));
  const days = $derived(!!(filter.from || filter.to) && !month);
  const COUNTS = { income: "Income", spending: "Spending", both: "Income and spending" };
  const KINDS = { in: "Money in", out: "Money out", transfer: "Transfers" };
  const chips = $derived<{ text: string; off: Partial<TxFilter> }[]>([
    ...(filter.text ? [{ text: `"${filter.text}"`, off: { text: undefined } }] : []),
    ...(month ? [{ text: monthName(month), off: { from: undefined, to: undefined } }] : []),
    ...(days ? [{ text: [filter.from && `from ${day(filter.from)}`, filter.to && `to ${day(filter.to)}`].filter(Boolean).join(" "), off: { from: undefined, to: undefined } }] : []),
    ...(filter.counts ? [{ text: COUNTS[filter.counts], off: { counts: undefined } }] : []),
    ...(filter.kind ? [{ text: KINDS[filter.kind], off: { kind: undefined } }] : []),
    ...(filter.excluded !== undefined ? [{ text: filter.excluded ? "Not counted" : "Counted", off: { excluded: undefined } }] : []),
    ...(filter.categories ? [{ text: filter.categories.length > 2 ? `${filter.categories.length} categories` : filter.categories.map((c) => c ?? NO_CATEGORY).join(", "), off: { categories: undefined } }] : []),
    ...(filter.accountIds ? [{ text: filter.accountIds.map((id) => accounts.find((a) => a.id === id)?.name ?? "Account").join(", "), off: { accountIds: undefined } }] : []),
    ...(filter.currency ? [{ text: filter.currency, off: { currency: undefined } }] : []),
    ...(filter.min !== undefined || filter.max !== undefined
      ? [{ text: filter.min === filter.max ? `exactly ${filter.min}` : [filter.min !== undefined && `from ${filter.min}`, filter.max !== undefined && `up to ${filter.max}`].filter(Boolean).join(" "), off: { min: undefined, max: undefined } }]
      : []),
    ...(filter.statementId !== undefined ? [{ text: file.data ?? "One statement", off: { statementId: undefined } }] : []),
  ]);
  /** While a date is typed, nothing is asked. */
  const pickDay = (part: "from" | "to", value: string) => (!value || isDay(value)) && show({ [part]: value });
  // WebKit shows today in an empty field.
  const date = (value?: string) => (value ? "" : "text-muted-foreground not-focus:text-transparent");
  let filtersOpen = $state(false);
  const NONE = "\0none";
  const kind = $derived(filter.excluded ? "excluded" : (filter.kind ?? ""));
  function pickKind(value: string) {
    const not = value === "excluded";
    show({ kind: not ? undefined : ((value || undefined) as TxFilter["kind"]), excluded: not || undefined, counts: undefined });
  }

  // ── Selection ──
  let chosen = $state.raw<{ key: string; ids: Set<number> }>({ key: "", ids: new Set() });
  const selected = $derived(chosen.key === key ? chosen.ids : new Set<number>());
  const select = (ids: Iterable<number>) => (chosen = { key, ids: new Set(ids) });
  async function selectAll() {
    const asked = key;
    try {
      const { rows } = await ipc.financeQuery("transactions", { filter, offset: 0, limit: data.data!.total });
      if (asked === key) select(rows.map((r) => r.id));
    } catch (e) {
      say(String(e));
    }
  }
  const ids = $derived([...selected]);
  async function exclude() {
    const what = some(ids.length, "payment");
    if (ids.length > MANY && !(await confirm({ title: `Stop counting ${what}?`, body: "They stay in the list, but count neither as income nor as spending.", action: `Don't count ${what}` }))) return;
    if (await tryAct("set_excluded", { ids, value: "other" }, (a) => `${some(a.count, "payment")} no longer ${a.count === 1 ? "counts" : "count"}`)) select([]);
  }

  // ── One payment ──
  let offer = $state.raw<{ shop: string; name: string; more: number; category: string } | null>(null);
  async function pick(t: Tx, category: string | null) {
    offer = null;
    const done = await categorize([t.id], category);
    if (done?.offer && category) offer = { ...done.offer, category };
    return !!done;
  }
  async function always() {
    const { shop: contains, category, name, more } = offer!;
    const what = some(more, "older payment");
    if (more > MANY && !(await confirm({ title: `Also change ${what}?`, action: `Change ${what}` }))) return;
    const text = `${name} is always ${category} from now on${more ? `, with ${what}` : ""}`;
    if (await tryAct("save_rule", { contains, category, alsoOlder: true }, text)) offer = null;
  }

  type Due = { account: { id: number; name: string }; out: boolean };
  type Open = { kind: "payment"; tx?: Tx } | { kind: "transfer"; tx: Tx } | { kind: "account" } | ({ kind: "balance_due" } & Due) | { kind: "balance"; id: number };
  let sheet = $state.raw<Open | null>(null);
  let closed = $state(0);
  // Called from an effect, which must not run again for `closed`.
  const onclosed = () => untrack(() => closed++);
  // A payment needs an account.
  const add = () => (sheet = accounts.some((a) => !a.closed && hasPayments(a)) ? { kind: "payment" } : { kind: "account" });
  async function firstAccount() {
    await lists.reload();
    sheet = { kind: "payment" };
  }

  async function save() {
    try {
      const done = await ipc.financeExport(filter);
      if (done) say(`Saved ${some(data.data?.total ?? 0, "payment")} as ${done.path.split("/").pop()}`);
    } catch (e) {
      say(String(e));
    }
  }
</script>

<PageHeader title="Transactions">
  {#snippet action()}
    <div class="flex items-center gap-2">
      <Button onclick={add} disabled={!lists.data}>Add a payment</Button>
      <PageMenu
        items={[
          ...(data.data?.total ? [{ label: "Save as CSV…", onselect: save }] : []),
          { label: "Categories and rules…", onselect: () => nav.go({ kind: "categories" }) },
        ]}
      />
    </div>
  {/snippet}
  <div class="flex flex-wrap items-center gap-2">
    <div class="relative min-w-48 flex-1">
      <Search class="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-muted-foreground" />
      <Input
        type="search"
        class="pl-8"
        placeholder="Name, note or amount"
        aria-label="Search payments"
        autocomplete="off"
        spellcheck={false}
        value={filter.text ?? ""}
        oninput={(e) => show({ text: e.currentTarget.value })}
      />
    </div>
    <MonthPicker {month} months={lists.data?.months ?? []} all other={days} onpick={(m) => show(m ? daysOf(m) : { from: undefined, to: undefined })} />
    <Button variant="outline" aria-expanded={filtersOpen} onclick={() => (filtersOpen = !filtersOpen)}><ListFilter /> Filter</Button>
  </div>
  {#if filtersOpen}
    <div role="group" aria-label="Filter" class="grid grid-cols-2 gap-3 rounded-xl border bg-card p-4 @2xl:grid-cols-5">
      <Field label="From"><Input type="date" class={date(filter.from)} value={filter.from ?? ""} onchange={(e) => pickDay("from", e.currentTarget.value)} /></Field>
      <Field label="To"><Input type="date" class={date(filter.to)} value={filter.to ?? ""} onchange={(e) => pickDay("to", e.currentTarget.value)} /></Field>
      <Field label="Account">
        <Select value={filter.accountIds?.length === 1 ? `${filter.accountIds[0]}` : ""} onchange={(e) => show({ accountIds: e.currentTarget.value ? [Number(e.currentTarget.value)] : undefined })}>
          <option value="">All</option>
          {#each accounts as a (a.id)}<option value={`${a.id}`}>{a.name}</option>{/each}
        </Select>
      </Field>
      <Field label="Category">
        <Select
          value={filter.categories?.length === 1 ? (filter.categories[0] ?? NONE) : ""}
          onchange={(e) => show({ categories: e.currentTarget.value ? [e.currentTarget.value === NONE ? null : e.currentTarget.value] : undefined })}
        >
          <option value="">All</option>
          <option value={NONE}>{NO_CATEGORY}</option>
          {#each categories as c (c.id)}<option value={c.name}>{c.name}</option>{/each}
        </Select>
      </Field>
      <Field label="Kind">
        <Select value={kind} onchange={(e) => pickKind(e.currentTarget.value)}>
          <option value="">All</option>
          {#each Object.entries(KINDS) as [value, label] (value)}<option {value}>{label}</option>{/each}
          <option value="excluded">Not counted</option>
        </Select>
      </Field>
    </div>
  {/if}
  {#if chips.length}
    <ul use:steady aria-label="Active filters" class="flex flex-wrap items-center gap-2">
      {#each chips as chip (Object.keys(chip.off)[0])}
        <li class="flex h-7 max-w-full items-center rounded-full border bg-card pl-3">
          <span class="truncate">{chip.text}</span>
          <Button variant="ghost" size="icon-sm" class="rounded-full" aria-label="Remove filter: {chip.text}" title="Remove filter" onclick={() => show(chip.off)}><X /></Button>
        </li>
      {/each}
      <li><Button variant="ghost" size="sm" onclick={() => nav.replace({ kind: "transactions" })}>Clear all</Button></li>
    </ul>
  {/if}
  <!-- What is selected, or a question about the last change, stays in view while scrolling. -->
  {#snippet stay()}
    {#if data.data?.total && !(data.error && other)}
      {@const { total, sums } = data.data}
      <div class="space-y-2">
        <div class="flex min-h-8 flex-wrap items-center gap-x-4 gap-y-2">
          {#if selected.size}
            <span class="font-medium">{selected.size.toLocaleString()} selected</span>
            {#if selected.size < total}<Button variant="link" class="px-0" onclick={selectAll}>Select all {total.toLocaleString()} found</Button>{/if}
            <div class="flex flex-wrap items-center gap-2">
              <CategorySelect
                label="Category for the selected payments"
                value={null}
                none="Set a category…"
                {categories}
                onpick={async (c) => {
                  if (await categorize(ids, c)) select([]);
                  return false;
                }}
              />
              <Button variant="outline" onclick={exclude}>Don't count</Button>
              <Button variant="destructive" onclick={async () => { if (await deletePayments(ids)) select([]); }}>Delete</Button>
              <Button variant="ghost" onclick={() => select([])}>Cancel</Button>
            </div>
          {:else}
            <p class="flex flex-wrap gap-x-4 text-muted-foreground tabular-nums">
              <span>{some(total, "payment")}</span>
              {#each sums as s (s.currency)}
                {@const [out, back] = [amount(s.out, s.currency, { code }), amount(s.in, s.currency, { code })]}
                <span>{out} out</span><span>{back} in</span>
                {#if filter.counts === "spending" && s.in}
                  <span class="font-medium text-foreground">= {amount(s.out - s.in, s.currency, { code })} spent</span>
                {:else if filter.counts === "both" && s.in && s.out}
                  <span class="font-medium text-foreground">= {amount(s.in - s.out, s.currency, { code, plus: true })}</span>
                {/if}
              {/each}
            </p>
          {/if}
        </div>
        {#if offer}
          <div role="group" aria-label="Always for this shop?" class="flex flex-wrap items-center gap-2 rounded-lg bg-accent px-3 py-1.5 text-accent-foreground">
            <span class="min-w-40 flex-1 break-words">Always use {offer.category} for {offer.name}?{offer.more ? ` ${some(offer.more, "more payment")}.` : ""}</span>
            <Button size="sm" variant="outline" class="text-foreground" onclick={always}>Always</Button>
            <Button size="sm" variant="ghost" onclick={() => (offer = null)}>Not now</Button>
          </div>
        {/if}
      </div>
    {/if}
  {/snippet}
</PageHeader>

<!-- After an error, old rows would stand under the new filters. -->
<Loaded from={data.error && other ? { data: undefined, error: data.error, reload: data.reload } : data}>
  <!-- `data-fill`: the place in the list is found again in the list, not in this. -->
  {#snippet loading()}<div data-fill class="overflow-clip"><Rows count={8} /></div>{/snippet}
  {#snippet children({ rows, total, quality, part, parts })}
    {#if total}
      <div class="flex min-h-64 flex-1 flex-col gap-3">
        <Quality {quality} {accounts} />
        <!-- Another page is another list: no payment of the last one gets the focus. -->
        {#key part}
          <PaymentTable {rows} {categories} {code} {selected} {closed} onselect={fits ? select : undefined} onpick={pick} onopen={(tx) => (sheet = { kind: "payment", tx })} />
        {/key}
      </div>
      {#if parts > 1}
        <PageBar label="Pages">
          <p class="flex-1 whitespace-nowrap text-muted-foreground tabular-nums">{((part - 1) * PART + 1).toLocaleString()}–{((part - 1) * PART + rows.length).toLocaleString()} of {total.toLocaleString()}</p>
          <div class="flex items-center gap-2">
            <Button variant="outline" disabled={part === 1} onclick={() => step(-1)}><ChevronLeft /> Previous</Button>
            <!-- It names the page that is shown: the chosen one only once it is loaded. -->
            <Select aria-label="Page" class="w-auto tabular-nums" bind:value={() => part, () => {}} onchange={(e) => { const to = e.currentTarget.selectedIndex + 1; e.currentTarget.selectedIndex = part - 1; turn(to); }}>
              {#each { length: parts }, i}<option value={i + 1}>Page {(i + 1).toLocaleString()} of {parts.toLocaleString()}</option>{/each}
            </Select>
            <Button variant="outline" disabled={part === parts} onclick={() => step(1)}>Next <ChevronRight /></Button>
          </div>
        </PageBar>
      {/if}
    {:else if key === "{}"}
      <EmptyState icon={List} text="Every payment from your statements, to search, sort and correct.">
        <Button variant="outline" onclick={() => nav.go({ kind: "import" })}>Import a statement</Button>
      </EmptyState>
    {:else}
      <EmptyState icon={Search} text="No payment fits these filters.">
        <Button variant="outline" onclick={() => nav.replace({ kind: "transactions" })}>Clear all filters</Button>
      </EmptyState>
    {/if}
  {/snippet}
</Loaded>

{#key sheet}
  {#if sheet?.kind === "payment"}
    <PaymentSheet tx={sheet.tx} {accounts} {categories} onother={(tx) => (sheet = { kind: "payment", tx })} ontransfer={(tx) => (sheet = { kind: "transfer", tx })} {onclosed} />
  {:else if sheet?.kind === "transfer"}
    <TransferSheet tx={sheet.tx} {accounts} onclosed={(due) => { onclosed(); if (due) sheet = { kind: "balance_due", ...due }; }} />
  {:else if sheet?.kind === "balance_due"}
    {@const { id, name } = sheet.account}
    <BalanceDueSheet {name} out={sheet.out} ontype={() => (sheet = { kind: "balance", id })} {onclosed} />
  {:else if sheet?.kind === "balance"}
    {@const account = accounts.find((a) => a.id === (sheet as { id: number }).id)}
    {#if account}<BalanceSheet {account} {onclosed} />{/if}
  {:else if sheet?.kind === "account"}
    <AccountSheet title="First, your account" onsaved={firstAccount} />
  {/if}
{/key}
