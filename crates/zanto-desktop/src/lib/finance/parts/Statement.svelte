<script lang="ts">
  import Loaded from "$lib/components/Loaded.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import Sheet from "$lib/components/Sheet.svelte";
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { amount, day } from "$lib/format";
  import { ipc, type Direction, type Statement, type StatementInfo, type StatementRow } from "$lib/ipc";
  import { confirm } from "$lib/stores/confirm.svelte";
  import { clearDraft, Draft, draft } from "$lib/stores/drafts.svelte";
  import { live } from "$lib/stores/live.svelte";
  import { usePlace, type Page } from "$lib/stores/nav.svelte";
  import { act, tryAct } from "./act";
  import Field from "./Field.svelte";
  import { files } from "./files.svelte";
  import Line from "./Line.svelte";
  import { AMOUNT_HINT, amountText, parseAmount } from "./money";
  import More from "./More.svelte";
  import Rows from "./Rows.svelte";
  import ScanCheck from "./ScanCheck.svelte";
  import Select from "./Select.svelte";
  import { steady } from "./steady";
  import { some, statementState, unchecked } from "./words";

  const nav = usePlace();
  /** One statement line by line. One that doesn't add up can be corrected here. `group` and `back`:
   * where the user came from. */
  let { id, group, back, onremove }: {
    id: number;
    group?: Extract<Page, { kind: "import" }>["group"];
    back?: Extract<Page, { kind: "import" }>["back"];
    onremove: (s: StatementInfo) => void;
  } = $props();

  const data = live(() => ipc.financeQuery("statement", { id }), "finance");
  const s = $derived(data.data);
  const held = $derived(s?.status === "held");
  /** The user has something to do here. */
  const waits = $derived(!!s && (held || unchecked(s)));
  const from = $derived(group ?? (held ? "statements" : waits ? "unchecked" : undefined));
  const money = (value: number, plus = false) => amount(value, s!.currency, { plus });
  /** The statement is finished or gone. Back to the files if it was opened from one of them. */
  const done = () => (back ? nav.back() : nav.replace({ kind: "import", tab: "todo", group: from }));

  // A scan: a yes for every payment and both balances, then it can be added. Rust holds to that.
  const scan = $derived(!!s?.scan && held);
  const accounts = live(() => ipc.financeQuery("accounts"), "finance");
  const card = $derived(accounts.data?.accounts.find((a) => a.id === s?.accountId)?.type === "credit");
  const checked = $derived(scan && s!.check === "verified" && !!s!.openingOk && !!s!.closingOk && s!.rows.every((r) => r.ignored || r.confirmed));

  async function finish(accept: boolean) {
    const added = await tryAct("finish_statement", { id, accept }, (a) =>
      [`${some(a.added, "payment")} added`, a.alreadyThere && `${a.alreadyThere} already there`, a.toReview && `${some(a.toReview, "question")} for you`].filter(Boolean).join(", "),
    );
    if (added) done();
  }
  async function accept() {
    if (await confirm({ title: "Add it although it doesn't add up?", body: "Your totals and your balance may be wrong then. The statement stays marked as accepted by you.", action: "Add anyway", destructive: true })) await finish(true);
  }
  async function discard() {
    if (!(await confirm({ title: `Discard ${s!.file}?`, body: "The statement and your corrections go. Nothing of it was counted yet, and you can import the file again.", action: "Discard statement", destructive: true }))) return;
    if (await tryAct("discard_statement", { id }, `Discarded ${s!.file}`)) done();
  }

  // ── Correct a row, or add a missing one ──
  type Form = { date: string; description: string; amount: string; direction: Direction | "" };
  let editing = $state.raw<{ row: StatementRow | null; after: number | null; key: string; form: Draft<Form> } | null>(null);
  let open = $state(false);
  function edit(row: StatementRow | null, after: StatementRow | null) {
    const key = row ? `statement-row:${row.id}` : `statement-row:${id}:new`;
    const from: Form = row
      ? { date: row.date, description: row.description, amount: amountText(row.amount, s!.currency), direction: row.direction ?? "" }
      : { date: after?.date ?? s!.start, description: "", amount: "", direction: "out" };
    editing = { row, after: after?.id ?? null, key, form: draft(key, from) };
    open = true;
  }
  const f = $derived(editing?.form.value);
  const typed = $derived(f && s ? parseAmount(f.amount, s.currency) : null);
  async function save() {
    const { row, after, key } = editing!;
    const fields = { date: f!.date, description: f!.description.trim(), amount: typed!, direction: f!.direction as Direction };
    if (row) await act("fix_statement_row", { id: row.id, ...fields }, "Corrected the payment");
    else await act("add_statement_row", { id, after, ...fields }, "Added the missing payment");
    clearDraft(key);
  }
  const ignore = (r: StatementRow) => tryAct("fix_statement_row", { id: r.id, ignored: !r.ignored }, r.ignored ? "The payment is used again" : "The payment is left out");

  let table = $state<HTMLElement>();
  const broken = $derived(s?.check === "held" && held ? s.break : null);
  const statusOf = (s: Statement) => (s.checked || s.status === "verified" ? "text-success-soft-foreground" : "text-warning-soft-foreground");
</script>

<PageHeader
  title={s?.file ?? "Statement"}
  back={back ? { name: back === "files" ? "Add files" : "Welcome", go: () => nav.back() }
    : from ? { name: "Needs you", go: () => nav.go({ kind: "import", tab: "todo", group: from }) }
    : { name: "Imported", go: () => nav.go({ kind: "import", tab: "imported" }) }}
>
  {#if s}<p class="text-muted-foreground">{s.account} · {day(s.start)} to {day(s.end)} · <span class={["font-medium", statusOf(s)]}>{statementState(s)}</span></p>{/if}
  {#snippet stay()}
    {#if s}
      <div use:steady class="flex flex-wrap items-center gap-2">
        {#if held}
          {#if scan}<Button disabled={!checked} onclick={() => finish(false)}>Add to my payments</Button>
          {:else if broken}<Button variant="outline" onclick={accept}>Add anyway…</Button>{:else}<Button onclick={() => finish(false)}>Add to my payments</Button>{/if}
          <Button variant="outline" onclick={() => edit(null, null)}>Add a missing first payment</Button>
          <Button variant="ghost" onclick={discard}>Discard statement…</Button>
        {:else}
          {#if waits}<Button onclick={() => tryAct("mark_checked", { id }, `${s.file} is marked as checked by you`)}>I checked these payments</Button>{/if}
          <Button variant={waits ? "outline" : "default"} onclick={() => nav.go({ kind: "transactions", filter: { statementId: id } })}>View payments</Button>
          <Button variant="ghost" onclick={async () => onremove(s)}>Remove statement…</Button>
        {/if}
      </div>
    {/if}
  {/snippet}
</PageHeader>

{#if files.waiting}
  <div class="mb-4">
    <Line>
      {files.waiting === 1 ? "1 file is" : `${files.waiting} files are`} waiting to be imported.
      {#snippet actions()}<Button variant="outline" size="sm" onclick={() => nav.go({ kind: "import" })}>Show</Button>{/snippet}
    </Line>
  </div>
{/if}

<Loaded from={data}>
  {#snippet loading()}<Rows count={8} />{/snippet}
  {#snippet children(s)}
    <div class="space-y-4">
      {#if scan}
        {#if s.check !== "verified" && s.rows.every((r) => r.ignored || r.confirmed) && s.openingOk && s.closingOk}
          <Line warn>The balance doesn't add up: the start and all payments don't give the end. A payment may be missing or wrong. Compare them with the picture again.</Line>
        {/if}
        {#each s.notes as note (note)}<p class="px-1 break-words text-muted-foreground">{note}</p>{/each}
        <ScanCheck {s} {money} {card} onedit={edit} onignore={ignore} />
      {:else}
      {#if held}
        <div role="status" class={["space-y-1 rounded-xl px-4 py-3", "border", broken ? "border-warning/40 bg-warning-soft/40" : "border-success/40 bg-success-soft/40"]}>
          {#if !broken}
            <p class="font-medium">Now it adds up.</p>
            <p>Nothing is counted until you add it.</p>
          {:else if broken.row === null}
            <p class="font-medium">The last balance doesn't fit.</p>
            <p>After all payments it should be {broken.expected === null ? "" : money(broken.expected)}, but the statement says {broken.printed === null ? "" : money(broken.printed)}. A payment may be missing or wrong.</p>
          {:else if broken.expected === null}
            <p class="font-medium">One payment doesn't say if money came in or went out.</p>
            <p>It is marked below. Correct it to choose.</p>
          {:else}
            <p class="font-medium">The balance stops adding up at one payment.</p>
            <p>After it the balance should be {money(broken.expected)}, but the statement says {broken.printed === null ? "" : money(broken.printed)}. Compare the marked payment with your paper or PDF. Maybe one before it is missing.</p>
          {/if}
          {#if broken && broken.rowId !== null}
            <Button variant="outline" size="sm" class="mt-2" onclick={() => table?.querySelector("[aria-current]")?.scrollIntoView({ block: "center" })}>Show the marked payment</Button>
          {/if}
        </div>
      {:else if waits}
        <Line warn>
          {s.status === "accepted" ? "You added this although its balance didn't add up." : s.opening !== null && s.closing !== null ? "zanto isn't sure that it read everything right." : "zanto didn't find both the start and the end balance."} Compare the payments with your statement.
        </Line>
      {/if}
      {#each s.notes as note (note)}<p class="px-1 break-words text-muted-foreground">{note}</p>{/each}

      <div class="overflow-clip rounded-xl border bg-card">
        <table bind:this={table} class="w-full table-fixed [&_button]:scroll-mt-10">
          <thead class="sticky top-(--page-header) z-10 bg-card text-xs text-muted-foreground">
            <tr class="border-b">
              <th class="py-2 pl-4 text-left font-medium">Payment</th>
              <th class="w-28 py-2 text-right font-medium @xl:w-32">Amount</th>
              <th class="hidden w-32 py-2 text-right font-medium @xl:table-cell">Balance</th>
              <th class="w-12"><span class="sr-only">Actions</span></th>
            </tr>
          </thead>
          <tbody>
            {#if s.opening !== null}
              <tr class="border-b text-muted-foreground"><td class="py-2 pl-4" colspan="2">Balance at the start <span class="tabular-nums @xl:hidden">{money(s.opening)}</span></td><td class="hidden py-2 text-right tabular-nums @xl:table-cell">{money(s.opening)}</td><td></td></tr>
            {/if}
            {#each s.rows as r (r.id)}
              {@const marked = r.id === broken?.rowId}
              <tr class={["border-b align-top last:border-0", marked && "bg-warning-soft"]} aria-current={marked ? "true" : undefined}>
                <td class="py-2 pl-4">
                  <div class={["break-words", r.ignored && "text-muted-foreground line-through"]}>{r.description || "No name"}</div>
                  <div class="text-xs text-muted-foreground">
                    {day(r.date)}{r.line ? ` · page ${r.page}, line ${r.line}` : ""}
                    {#if r.ignored}· left out{/if}
                    {#if r.added}· added by you{/if}
                    {#if r.balance !== null}<span class="block @xl:hidden">Balance {money(r.balance)}</span>{/if}
                  </div>
                  {#if r.changed && !r.added}
                    <div class="text-xs break-words text-muted-foreground">In the file: {day(r.printed.date)}, {r.printed.description}, {r.printed.direction === null ? "? " : ""}{money(r.printed.direction === "out" ? -r.printed.amount : r.printed.amount)}</div>
                  {/if}
                </td>
                <td class={["py-2 text-right tabular-nums", r.ignored && "text-muted-foreground line-through"]}>{r.direction === null ? `? ${money(r.amount)}` : money(r.direction === "in" ? r.amount : -r.amount, true)}</td>
                <td class="hidden py-2 text-right text-muted-foreground tabular-nums @xl:table-cell">{r.balance === null ? "" : money(r.balance)}</td>
                <td class="py-1 pr-2 text-right">
                  {#if held}
                    <More
                      small
                      label="Correct {r.description}, {day(r.date)}"
                      items={[
                        { label: "Correct this payment…", onselect: () => edit(r, null) },
                        { label: "Add a missing one below…", onselect: () => edit(null, r) },
                        { label: r.ignored ? "Use this payment" : "Leave this payment out", onselect: () => ignore(r) },
                      ]}
                    />
                  {/if}
                </td>
              </tr>
            {/each}
            {#if s.closing !== null}
              <tr class="text-muted-foreground"><td class="py-2 pl-4" colspan="2">Balance at the end <span class="tabular-nums @xl:hidden">{money(s.closing)}</span></td><td class="hidden py-2 text-right tabular-nums @xl:table-cell">{money(s.closing)}</td><td></td></tr>
            {/if}
          </tbody>
        </table>
      </div>
      {/if}
    </div>
  {/snippet}
</Loaded>

{#if editing}
  {@const { form, key } = editing}
  <Sheet
    bind:open
    title={editing.row ? "Correct a payment" : "Add a missing payment"}
    changed={form.changed}
    canSave={!!form.value.date && !!form.value.direction && !!typed && typed > 0}
    onsave={save}
    ondiscard={() => clearDraft(key)}
  >
    <div class="space-y-4">
      <Field label="Name"><Input bind:value={form.value.description} autocomplete="off" /></Field>
      <div class="grid grid-cols-2 gap-3">
        <Field label="Amount ({s!.currency})" error={form.value.amount.trim() && !typed && AMOUNT_HINT}><Input inputmode="decimal" autocomplete="off" class="text-right tabular-nums" bind:value={form.value.amount} /></Field>
        <Field label="Date"><Input type="date" bind:value={form.value.date} /></Field>
      </div>
      <Field label="In or out">
        <Select bind:value={form.value.direction}>
          <option value="" disabled>Choose</option>
          <option value="out">Money out</option>
          <option value="in">Money in</option>
        </Select>
      </Field>
      {#if editing.row}<p class="text-xs text-muted-foreground">What the file says is kept and shown next to your correction.</p>{/if}
    </div>
  </Sheet>
{/if}
