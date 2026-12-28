<script lang="ts">
  import { untrack } from "svelte";
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { amount, day } from "$lib/format";
  import type { Account, Ask, Choices, ColumnUse, Direction, PrintedRow, ReadFile } from "$lib/ipc";
  import { clearDraft, draft } from "$lib/stores/drafts.svelte";
  import Field from "./Field.svelte";
  import Select from "./Select.svelte";
  import { inWords, some } from "./words";

  /** What a file leaves open. Without an answer nothing is guessed. `all`: to change how it was read. */
  let { path, read, given, accountId, accounts, all = false, others = 0, onanswer, onaccount }: {
    path: string;
    read: ReadFile;
    given: Choices;
    accountId: number | null;
    accounts: Account[];
    all?: boolean;
    /** How many more files have no account yet. */
    others?: number;
    onanswer: (choices: Choices, accountId: number | null, forAll: boolean) => void;
    /** Makes a new account. */
    onaccount: () => void;
  } = $props();

  const USES: Record<ColumnUse, string> = {
    date: "Date", description: "Name of the payment", reference: "Reference", category: "Category", debit: "Money out", credit: "Money in",
    amount: "Amount", mark: "In or out (CR, DR)", balance: "Balance",
  };
  const MAPPED: Ask[] = ["columns", "dayFirst", "decimal", "unsignedIs"];
  const has = (ask: Ask) => read.asks.includes(ask) || (all && MAPPED.includes(ask));

  // The page builds this anew for each answer of the file.
  const c = untrack(() => read.choices);
  const known = (value: unknown, text: string) => (untrack(() => all) && value !== undefined ? text : "");
  const form = untrack(() =>
    draft(`import:${path}:${all ? "all" : read.asks.join()}`, {
      account: accountId ?? read.suggestedAccountId,
      forAll: true,
      uses: read.columns.map((_, i) => (Object.entries(c.columns ?? {}).find(([, at]) => at === i)?.[0] ?? "") as ColumnUse | ""),
      dayFirst: known(c.yearFirst ?? c.dayFirst, c.yearFirst ? "year" : c.dayFirst ? "day" : "month"),
      decimal: known(c.decimal, c.decimal ?? ""),
      // If it is asked, this is only a suggestion.
      unsignedIs: c.unsignedIs ?? "",
      kinds: read.kinds.map(() => "" as Direction | ""),
      feeInside: "",
      belongs: "",
      year: "",
      amountColumn: null as number | null,
      otherCurrency: "",
      totalRows: "",
      takenBack: "",
      afterBalance: "",
      after: [] as number[],
    }),
  );
  const f = $derived(form.value);
  /** The file may be of another account. */
  const doubt = $derived(has("accountType") || has("sameElsewhere"));
  /** "26-03-02" can begin with the year. */
  const shortDate = $derived(read.sample.flat().find((text) => /^\d\d([-./])\d\d\1\d\d$/.test(text)));
  const uses = $derived(f.uses.filter(Boolean));
  const ready = $derived(
    (!has("account") || f.account !== null) &&
      (!has("columns") || (uses.includes("date") && (["debit", "credit", "amount"] as const).some((u) => uses.includes(u)) && new Set(uses).size === uses.length)) &&
      (all || ((!has("dayFirst") || !!f.dayFirst) && (!has("decimal") || !!f.decimal) && (!has("unsignedIs") || !!f.unsignedIs))) &&
      (!has("kinds") || f.kinds.every(Boolean)) &&
      (!has("feeInside") || !!f.feeInside) &&
      (!doubt || f.belongs === "here" || (f.belongs === "other" && f.account !== accountId)) &&
      (!has("year") || /^(19|20)\d\d$/.test(f.year.trim())) &&
      (!has("amountColumn") || f.amountColumn !== null) &&
      (!has("otherCurrency") || !!f.otherCurrency) &&
      (!has("totalRows") || !!f.totalRows) &&
      (!has("takenBack") || !!f.takenBack) &&
      (!has("afterBalance") || !!f.afterBalance),
  );

  function answer() {
    const f = $state.snapshot(form.value);
    const next: Choices = { ...given };
    if (has("columns")) next.columns = Object.fromEntries(f.uses.flatMap((use, i) => (use ? [[use, i]] : [])));
    if (f.dayFirst) {
      next.yearFirst = f.dayFirst === "year" || undefined;
      next.dayFirst = next.yearFirst ? undefined : f.dayFirst === "day";
    }
    if (f.decimal) next.decimal = f.decimal as "." | ",";
    if (f.unsignedIs) next.unsignedIs = f.unsignedIs as Direction;
    if (has("kinds")) next.kinds = { ...given.kinds, ...Object.fromEntries(read.kinds.map(({ kind }, i) => [kind.toLowerCase(), f.kinds[i] as Direction])) };
    if (f.feeInside) next.feeInside = f.feeInside === "yes";
    if (f.belongs === "here") {
      if (has("accountType")) next.statementIs = read.looksLike!;
      if (has("sameElsewhere")) next.alsoHere = true;
    }
    if (f.year) next.year = Number(f.year);
    if (f.amountColumn !== null) next.columns = { ...next.columns, amount: f.amountColumn };
    if (f.otherCurrency) next.otherCurrency = f.otherCurrency as Choices["otherCurrency"];
    if (f.totalRows) next.totalRows = f.totalRows as Choices["totalRows"];
    if (f.takenBack) next.takenBack = f.takenBack as Choices["takenBack"];
    if (f.afterBalance) {
      const every = read.sameDay!.rows.map((r) => r.position);
      next.afterBalance = f.afterBalance === "all" ? [] : f.afterBalance === "none" ? every : f.after;
    }
    clearDraft(`import:${path}:${all ? "all" : read.asks.join()}`);
    onanswer(next, f.account, f.forAll);
  }
  const money = (value: number) => amount(value, read.currency ?? "USD");
</script>

{#snippet choice(group: "dayFirst" | "decimal" | "unsignedIs" | "feeInside" | "belongs" | "otherCurrency" | "totalRows" | "takenBack" | "afterBalance", question: string, options: [string, string][])}
  <fieldset class="space-y-1.5">
    <legend class="mb-1.5 font-medium">{question}</legend>
    {#each options as [value, label] (value)}
      <label class="flex items-start gap-2"><input type="radio" class="mt-0.5 size-4 accent-primary" {value} bind:group={form.value[group]} />{label}</label>
    {/each}
  </fieldset>
{/snippet}
{#snippet row(r: PrintedRow)}
  <span class="flex min-w-0 flex-1 justify-between gap-3"><span class="min-w-0 break-words">{day(r.date)} · {r.description}</span><span class="tabular-nums">{money(r.direction === "in" ? r.amount : -r.amount)}</span></span>
{/snippet}

<form class="space-y-4 rounded-lg bg-muted/60 p-4" onsubmit={(e) => { e.preventDefault(); if (ready) answer(); }}>
  {#if doubt}
    {#if has("sameElsewhere")}
      <p>These payments are already in {read.sameIn}.</p>
    {:else}
      <p>This looks like a {read.looksLike === "card" ? "credit card" : "bank account"} statement, but {read.account} is {read.looksLike === "card" ? "a bank account" : "a credit card"}.</p>
    {/if}
    {@render choice("belongs", `Is it from ${read.account}?`, [["here", "Yes"], ["other", "No, from another account"]])}
  {/if}
  {#if has("account") || (doubt && f.belongs === "other")}
    <div class="max-w-sm space-y-2">
      {#if accounts.length}
        <Field label="Which account is this from?" hint={read.suggestedAccountId !== null ? "Suggested, because the file looks like an earlier one." : undefined}>
          <Select bind:value={form.value.account}>
            {#if f.account === null}<option value={null} disabled>Choose an account</option>{/if}
            {#each accounts as a (a.id)}<option value={a.id}>{a.name} ({a.currency})</option>{/each}
          </Select>
        </Field>
        {#if others}
          <label class="flex items-center gap-2"><input type="checkbox" class="size-4 accent-primary" bind:checked={form.value.forAll} />Also for {some(others, "other file")}</label>
        {/if}
      {:else}
        <p>First tell zanto about the account this file is from.</p>
      {/if}
      <Button variant={accounts.length ? "ghost" : "default"} size="sm" onclick={onaccount}>Add an account</Button>
    </div>
  {/if}

  {#if has("columns") || has("dayFirst") || has("decimal")}
    <div class="overflow-x-auto rounded-lg border bg-card" role="group" aria-label="The first lines of the file">
      <table class="w-full text-xs">
        <thead>
          <tr class="border-b text-left align-bottom">
            {#each read.columns as name, i (i)}
              <th class="min-w-32 p-2 font-medium">
                {name}
                {#if has("columns")}
                  <Select class="mt-1 font-normal" aria-label="What is in the column {name}?" bind:value={form.value.uses[i]}>
                    <option value="">Not used</option>
                    {#each Object.entries(USES) as [value, label] (value)}<option {value}>{label}</option>{/each}
                  </Select>
                {/if}
              </th>
            {/each}
          </tr>
        </thead>
        <tbody>
          {#each read.sample as line, l (l)}
            <tr class="border-b last:border-0">{#each read.columns as _, i (i)}<td class="p-2 tabular-nums">{line[i] ?? ""}</td>{/each}</tr>
          {/each}
        </tbody>
      </table>
    </div>
    {#if has("columns")}<p class="text-xs text-muted-foreground">{read.asks.includes("columns") && read.unusedColumns.length ? `Not clear: ${read.unusedColumns.map((i) => read.columns[i]).join(", ")}. ` : ""}zanto needs the date, and an amount or separate columns for money in and money out. Each only once.</p>{/if}
  {/if}

  {#if has("dayFirst")}{@render choice("dayFirst", "In a date like 01/12, what comes first?", [
    ["day", "The day: 1 December"], ["month", "The month: 12 January"],
    ...(shortDate ? [["year", `The year: ${shortDate} is from 20${shortDate.slice(0, 2)}`] as [string, string]] : []),
  ].filter(([order]) => !read.dateOrders.length || read.dateOrders.some((o) => o === order)) as [string, string][])}{/if}
  {#if has("decimal")}
    {#if read.unclearAmount}
      {@const printed = read.unclearAmount}
      <!-- The smaller one first. -->
      {@const signs = (printed.includes(".") ? [".", ","] : [",", "."]) as ("." | ",")[]}
      {@const words = signs.map((sign) => inWords(printed, sign))}
      {@render choice("decimal", `Is ${printed} ${words[0]}, or ${words[1]}?`, signs.map((sign, i) => [sign, words[i].charAt(0).toUpperCase() + words[i].slice(1)]))}
    {:else}
      {@render choice("decimal", "How are amounts written?", [[".", "1,234.50"], [",", "1.234,50"]])}
    {/if}
  {/if}
  {#if has("unsignedIs")}
    <div class="space-y-1.5">
    {#if read.unsignedRow}
      {@const r = read.unsignedRow}
      {@render choice("unsignedIs", `${r.description} ${money(r.amount)}: did you spend this or receive it?`, [["out", "I spent it"], ["in", "I received it"]])}
    {:else}
      {@render choice("unsignedIs", "An amount without a plus or minus is", [["out", "Money out"], ["in", "Money in"]])}
    {/if}
    <p class="text-xs text-muted-foreground">Your answer counts for every amount in this file without a plus or minus.</p>
    </div>
  {/if}
  {#if has("kinds")}
    {#each read.kinds as { kind, row: r }, i (kind)}
      <fieldset class="space-y-1.5">
        <legend class="mb-1.5 font-medium">{kind}, for example {r.description} {money(r.amount)}: did you spend this or receive it?</legend>
        {#each [["out", "I spent it"], ["in", "I received it"]] as [value, label] (value)}
          <label class="flex items-start gap-2"><input type="radio" class="mt-0.5 size-4 accent-primary" {value} bind:group={form.value.kinds[i]} />{label}</label>
        {/each}
      </fieldset>
    {/each}
    <p class="text-xs text-muted-foreground">Each answer counts for every payment of that kind in this file. If one kind has both, choose the PDF from your bank instead.</p>
  {/if}
  {#if has("feeInside") && read.feeRow}
    {@const { row: r, fee } = read.feeRow}
    {@render choice("feeInside", `${r.description} ${money(r.amount)}, with a fee of ${money(fee)}: is the fee part of the ${money(r.amount)}?`, [["yes", "Yes, it is in it"], ["no", "No, it was charged on top"]])}
  {/if}
  {#if has("year")}
    <div class="max-w-sm"><Field label="The dates have no year. In which year does this statement end?" hint={given.year ? `The file doesn't fit ${given.year}.` : undefined}><Input inputmode="numeric" maxlength={4} bind:value={form.value.year} /></Field></div>
  {/if}
  {#if has("amountColumn")}
    <fieldset class="space-y-1.5">
      <legend class="mb-1.5 font-medium">This file has {read.amountColumns.length === 2 ? "two amounts" : "several amounts"}. Which one is in the currency of your account{read.currency ? ` (${read.currency})` : ""}?</legend>
      {#each read.amountColumns as i (i)}
        <label class="flex items-start gap-2"><input type="radio" class="mt-0.5 size-4 accent-primary" value={i} bind:group={form.value.amountColumn} /><span>{read.columns[i]}<span class="text-muted-foreground">, for example {read.sample[0]?.[i] ?? ""}</span></span></label>
      {/each}
    </fieldset>
  {/if}
  {#if has("otherCurrency")}
    {@render choice("otherCurrency", `Some payments say ${read.otherCurrencies.join(", ")}. Is their amount in the currency of your account${read.currency ? ` (${read.currency})` : ""}?`, [
      ["same", "Yes, import them"],
      ["skip", "No, leave these payments out"],
    ])}
  {/if}
  {#if has("totalRows")}
    <div class="space-y-2">
      <p>A line like this can be a sum, belong to another table, or repeat a payment.</p>
      <ul class="space-y-1 rounded-lg border bg-card p-3">{#each read.totalRows as r, i (i)}<li class="flex">{@render row(r)}</li>{/each}</ul>
      {@render choice("totalRows", read.totalRows.length === 1 ? "Is this line one of your payments?" : "Are these lines all your payments?", [
        ["skip", `No, leave ${read.totalRows.length === 1 ? "it" : "them"} out`],
        ["import", `Yes, import ${read.totalRows.length === 1 ? "it" : "them"}`],
      ])}
    </div>
  {/if}
  {#if has("takenBack")}
    {@const one = read.takenBackRows.length === 1}
    <div class="space-y-2">
      <ul class="space-y-1 rounded-lg border bg-card p-3">{#each read.takenBackRows as r, i (i)}<li class="flex">{@render row(r)}</li>{/each}</ul>
      {@render choice("takenBack", `The file calls ${one ? "this payment" : "these payments"} reversed or refunded. Did the money come back in a line of its own?`, [
        ["import", `Yes, count ${one ? "this payment" : "these payments"} too`],
        ["skip", `No, leave ${one ? "it" : "them"} out`],
      ])}
    </div>
  {/if}
  {#if has("afterBalance") && read.sameDay}
    {@const s = read.sameDay}
    <div class="space-y-2">
      <p>You typed a balance of {money(s.balance)} for {day(s.date)}. The file has {some(s.rows.length, "payment")} from that day.</p>
      {#if f.afterBalance !== "some"}
        <ul class="space-y-1 rounded-lg border bg-card p-3">{#each s.rows as r (r.position)}<li class="flex">{@render row(r)}</li>{/each}</ul>
      {/if}
      {@render choice("afterBalance", "Were they already in that balance?", [
        ["all", s.rows.length === 1 ? "Yes" : "Yes, all of them"],
        ["none", s.rows.length === 1 ? "No, it came later" : "No, they all came later"],
        ...(s.rows.length > 1 ? [["some", "Only some of them"] as [string, string]] : []),
      ])}
      {#if f.afterBalance === "some"}
        <fieldset class="space-y-1.5 rounded-lg border bg-card p-3">
          <legend class="sr-only">Payments that came later</legend>
          <p class="text-xs text-muted-foreground">Tick what came after you looked at the balance.</p>
          {#each s.rows as r (r.position)}
            <label class="flex items-start gap-2"><input type="checkbox" class="mt-0.5 size-4 accent-primary" value={r.position} bind:group={form.value.after} />{@render row(r)}</label>
          {/each}
        </fieldset>
      {/if}
    </div>
  {/if}

  <Button type="submit" disabled={!ready}>{all ? "Read it like this" : "Continue"}</Button>
</form>
