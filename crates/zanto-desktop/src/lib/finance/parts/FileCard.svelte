<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { amount, day } from "$lib/format";
  import { ipc, type Account, type StatementInfo } from "$lib/ipc";
  import { tick } from "svelte";
  import { usePlace, type Page } from "$lib/stores/nav.svelte";
  import FileText from "@lucide/svelte/icons/file-text";
  import X from "@lucide/svelte/icons/x";
  import { tryAct } from "./act";
  import Field from "./Field.svelte";
  import FileQuestions from "./FileQuestions.svelte";
  import { doesntAddUp, files, resultOf, type Item } from "./files.svelte";
  import { AMOUNT_HINT, parseAmount } from "./money";
  import { steady } from "./steady";
  import Select from "./Select.svelte";
  import { sentence, some, statementState } from "./words";

  const nav = usePlace();
  let { item = $bindable(), accounts, statement, onaccount }: {
    item: Item;
    /** Open ones. */
    accounts: Account[];
    /** Once imported. */
    statement?: StatementInfo;
    onaccount: () => void;
  } = $props();

  const read = $derived(item.answer && !item.answer.problem ? item.answer : null);
  const problem = $derived(item.answer?.problem ?? null);
  const result = $derived(resultOf(item));
  const account = $derived(accounts.find((a) => a.id === item.accountId));
  const card = $derived(account?.type === "credit");
  const money = (value: number, plus = false) => amount(value, read?.currency ?? "USD", { plus });
  const balance = (value: number) => money(card ? -value : value);
  const imported = $derived(item.imported);
  const held = $derived(imported?.status === "held" && (statement?.status ?? "held") === "held");

  const badge = $derived(
    item.busy ? { text: files.importing ? "Importing…" : "Reading…", colour: "text-muted-foreground" }
    : item.error || problem ? { text: "Not imported", colour: "bg-destructive-soft text-destructive-soft-foreground" }
    : statement ? { text: statementState(statement), colour: statement.status === "verified" ? "bg-success-soft text-success-soft-foreground" : "bg-warning-soft text-warning-soft-foreground" }
    : read?.asks.length ? { text: "A question for you", colour: "bg-accent text-accent-foreground" }
    : read?.scan ? { text: "A scan, to check", colour: "bg-warning-soft text-warning-soft-foreground" }
    : result?.status === "verified" ? { text: "Balance checked", colour: "bg-success-soft text-success-soft-foreground" }
    : result ? { text: result.status === "held" ? "Doesn't add up" : "Not checked", colour: "bg-warning-soft text-warning-soft-foreground" }
    : null,
  );

  // ── A balance that doesn't add up ──
  /** Which payment it is, in the words of the page that corrects it. */
  const wrong = $derived.by(() => {
    if (!doesntAddUp(item)) return "";
    const { row, expected } = result!.break!;
    if (row === null) return "The last balance doesn't fit. A payment may be missing or wrong.";
    const { description, date } = result!.rows[row];
    const at = `${description || "No name"}, ${day(date)}`;
    return expected === null ? `${at} doesn't say if money came in or went out.` : `The balance stops adding up at ${at}.`;
  });
  type Back = Extract<Page, { kind: "import" }>["back"];
  const open = (statementId: number, back: Back = nav.page.kind === "first_start" ? "first_start" : undefined) =>
    nav.go({ kind: "import", statementId, ...(back && { back }) });
  let section = $state<HTMLElement>();
  /** Imports this file alone, held, and opens the page that corrects it. */
  async function correct() {
    if (files.reading || files.importing) return;
    const from = nav.page;
    const done = await files.importOne(item);
    // The user has gone elsewhere meanwhile.
    if (nav.page !== from) return;
    if (done?.status === "held") return open(done.statementId, from.kind === "first_start" ? "first_start" : "files");
    // The button is gone: on to what the card says now.
    await tick();
    section?.querySelector<HTMLElement>("[role=alert] button, select, input, [data-go-on]")?.focus();
  }

  /** The other files with the same question. */
  const withoutAccount = () => files.items.filter((i) => i.path !== item.path && !i.busy && i.answer && !i.answer.problem && i.answer.asks.includes("account"));

  // ── How it was read ──
  let changing = $state(false);
  const how = $derived.by(() => {
    if (!read?.columns.length) return "";
    const { dayFirst, yearFirst, decimal, unsignedIs, columns = {} } = read.choices;
    const named = (use: keyof typeof columns, text: string) => (columns[use] === undefined ? [] : [`column "${read.columns[columns[use]!]}" = ${text}`]);
    return [
      ...(yearFirst ? ["Year first"] : dayFirst === undefined ? [] : [dayFirst ? "Day first" : "Month first"]),
      ...(decimal ? [`amounts like ${decimal === "." ? "1,234.50" : "1.234,50"}`] : []),
      ...(unsignedIs ? [`no sign = money ${unsignedIs}`] : []),
      ...named("debit", "money out"), ...named("credit", "money in"), ...named("amount", "amount"), ...named("balance", "balance"),
    ].join(" · ");
  });
  function reread(change: Partial<Item>) {
    if (item.busy) return;
    changing = false;
    Object.assign(item, change);
    return files.read(item);
  }
  async function forget() {
    const id = read!.layoutId!;
    if (await tryAct("forget_layout", { id }, "zanto has forgotten how to read these files")) await reread({ choices: {} });
  }

  // ── Balances from the paper ──
  const currency = $derived(read?.currency ?? "USD");
  const [start, end] = $derived([parseAmount(item.typed.opening, currency), parseAmount(item.typed.closing, currency)]);
  function check(e: Event) {
    e.preventDefault();
    const sign = card ? -1 : 1;
    if (start !== null && end !== null) reread({ balances: { opening: start * sign, closing: end * sign } });
  }
</script>

<section use:steady bind:this={section} aria-label={item.name} data-file={item.path} class="space-y-3 rounded-xl border bg-card p-4 dark:scheme-dark">
  <div class="flex items-center gap-3">
    <FileText class="size-4 shrink-0 text-muted-foreground" />
    <h3 class="min-w-0 flex-1 truncate text-sm font-medium" title={item.name}>{item.name}</h3>
    {#if badge}<span role="status" class="shrink-0 rounded-full px-2.5 py-0.5 text-xs font-medium {badge.colour}">{badge.text}</span>{/if}
    {#if item.busy && item.name.toLowerCase().endsWith(".pdf")}
      <!-- Only a scan takes long enough to press it. -->
      <Button variant="ghost" size="sm" aria-label="Cancel reading {item.name}" onclick={() => ipc.cancelScan()}>Cancel</Button>
    {/if}
    {#if !item.busy}
      <Button variant="ghost" size="icon-sm" aria-label="{imported ? 'Hide' : 'Remove'} {item.name}" title={imported ? "Hide" : "Remove from this list"} onclick={() => files.remove(item)}><X /></Button>
    {/if}
  </div>

  {#snippet correction()}
    <div class="space-y-2">
      <p>{wrong} {changing ? "A wrong column can cause this too." : "Until it is corrected, nothing of this file counts."}</p>
      <Button variant="outline" size="sm" disabled={files.reading > 0 || files.importing} onclick={correct}>Correct it</Button>
    </div>
  {/snippet}

  {#snippet notes()}
    {#if result?.pending}<p>{some(result.pending, "pending payment")} left out. {result.pending === 1 ? "It comes" : "They come"} with your next file.</p>{/if}
    {#each result?.notes ?? [] as note (note)}<p>{note}</p>{/each}
  {/snippet}
  {#if item.error}
    <div role="alert" class="flex flex-wrap items-center gap-3">
      <p class="min-w-0 flex-1">{sentence(item.error)}</p>
      <Button variant="outline" size="sm" disabled={item.busy} onclick={() => files.read(item)}>Try again</Button>
    </div>
  {:else if problem}
    <p role="alert">{sentence(problem.text)}</p>
    {#if problem.code === "scan_failed"}
      <Button variant="outline" size="sm" disabled={item.busy} onclick={() => files.read(item)}>Try again</Button>
    {/if}
    {#if problem.code === "password_needed" || problem.code === "wrong_password"}
      <form class="flex max-w-md items-end gap-2" onsubmit={(e) => { e.preventDefault(); if (item.password) reread({}); }}>
        <div class="flex-1"><Field label="Password of the file"><Input type="password" autocomplete="off" bind:value={item.password} /></Field></div>
        <Button type="submit" variant="outline" disabled={!item.password || item.busy}>Open</Button>
      </form>
      <p class="text-xs text-muted-foreground">It is used once and not saved.</p>
    {:else if problem.code === "wrong_currency"}
      <div class="flex max-w-sm flex-wrap items-end gap-2">
        <div class="flex-1">
          <Field label="Which account is this from?">
            <Select bind:value={() => item.accountId, (accountId) => reread({ accountId, choices: {} })}>
              {#each accounts as a (a.id)}<option value={a.id}>{a.name} ({a.currency})</option>{/each}
            </Select>
          </Field>
        </div>
        <Button variant="ghost" onclick={onaccount}>Add an account</Button>
      </div>
    {/if}
  {:else if imported}
    {@render notes()}
    {#if held}
      <p>{read?.scan ? "It is from a scan, so nothing is counted until you have said yes to every payment." : "Its balance doesn't add up, so nothing is counted until you have looked at it."}</p>
      <Button size="sm" data-go-on onclick={() => open(imported.statementId)}>Check it</Button>
    {:else}
      <p>
        {[
          imported.status === "held" ? "Its payments are in your list now" : `${imported.added} added`,
          imported.alreadyThere && `${imported.alreadyThere} already there`,
          imported.categorized && `${imported.categorized} sorted by your rules`,
          imported.toReview && `${some(imported.toReview, "question")} for you`,
        ].filter(Boolean).join(", ")}{account ? `, in ${account.name}` : ""}.
      </p>
      {#if imported.sameEndAs}
        <p>Very probably these are the same payments as in {imported.sameEndAs}: both files end with the same balance. They count twice until you decide.</p>
      {/if}
      <Button variant="outline" size="sm" data-go-on onclick={() => nav.go({ kind: "transactions", filter: { statementId: imported.statementId } })}>View payments</Button>
    {/if}
  {:else if read && (read.asks.length || changing)}
    {#key read}
      <FileQuestions
        path={item.path}
        {read}
        given={item.choices}
        accountId={item.accountId}
        {accounts}
        all={changing}
        others={read.asks.includes("account") ? withoutAccount().length : 0}
        {onaccount}
        onanswer={(choices, accountId, forAll) => {
          const others = forAll && read.asks.includes("account") ? withoutAccount() : [];
          reread({ choices, accountId });
          for (const other of others) {
            other.accountId = accountId;
            files.read(other);
          }
        }}
      />
    {/key}
    {#if wrong}{@render correction()}{/if}
  {:else if read && result}
    <dl class="flex flex-wrap gap-x-8 gap-y-2">
      {#each [["Account", read.account], ["Payments", `${result.rows.length}, ${day(result.start)} to ${day(result.end)}`], ["Money in", money(result.moneyIn)], ["Money out", money(result.moneyOut)], ...(result.closing === null ? [] : [[card ? "You owe at the end" : "Balance at the end", balance(result.closing)]])] as [name, value] (name)}
        <div class="min-w-0"><dt class="text-xs text-muted-foreground">{name}</dt><dd class="break-words tabular-nums">{value}</dd></div>
      {/each}
    </dl>
    {#if read.scan}
      <p>This is a scan. After importing it you check every payment beside the picture of the page. Until then it doesn't count.</p>
    {:else if wrong}
      {@render correction()}
    {:else if result.status === "verified" && !result.openingConfirmed}
      <p>The file has no balance at its start, so a mistake above its first balance can't be noticed.</p>
    {/if}
    {@render notes()}
    {#if result.beforeBalance}
      <p>{some(result.beforeBalance, "payment")} {result.beforeBalance === 1 ? "is" : "are"} from before your balance date, so the balance stays as it is.</p>
    {/if}
    {#if read.scan}
      <!-- Its balances are typed and confirmed beside the picture. -->
    {:else if result.status === "unverified" && !item.balances && result.opening !== null && result.closing !== null}
      <p>So the balances don't prove these payments. Compare them with your statement before you import them.</p>
    {:else if result.status === "unverified" || item.balances}
      <form class="space-y-3 rounded-lg bg-muted/60 p-4" onsubmit={check}>
        <p>
          {item.balances ? (result.status === "unverified" ? "Your balances don't prove these payments." : "Checked with the balances you typed.") : "zanto didn't find both the start and the end balance. Type them from your statement, if you have them."}
          {#if card && !item.name.toLowerCase().endsWith(".pdf")}For a card, use the PDF if you can. It usually has balances.{/if}
        </p>
        <div class="flex flex-wrap items-start gap-3">
          <div class="w-36"><Field label={card ? "Owed at the start" : "Start balance"} error={item.typed.opening.trim() && start === null && AMOUNT_HINT}><Input inputmode="decimal" autocomplete="off" class="text-right tabular-nums" bind:value={item.typed.opening} /></Field></div>
          <div class="w-36"><Field label={card ? "Owed at the end" : "End balance"} error={item.typed.closing.trim() && end === null && AMOUNT_HINT}><Input inputmode="decimal" autocomplete="off" class="text-right tabular-nums" bind:value={item.typed.closing} /></Field></div>
          <Button type="submit" variant="outline" class="mt-6" disabled={start === null || end === null || item.busy}>Check</Button>
        </div>
      </form>
    {/if}
    <details class="group">
      <summary class="w-fit cursor-pointer rounded-sm font-medium outline-none focus-visible:ring-2 focus-visible:ring-ring">See all {some(result.rows.length, "payment")}</summary>
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <div class="mt-2 max-h-80 overflow-y-auto rounded-lg border" tabindex="0" role="region" aria-label="Payments in {item.name}">
        <table class="w-full">
          <tbody>
            {#each result.rows as r, i (i)}
              <tr class="border-b last:border-0">
                <td class="py-1.5 pl-3 whitespace-nowrap text-muted-foreground tabular-nums">{day(r.date)}</td>
                <td class="px-3 py-1.5 break-words">{r.description}</td>
                <td class="py-1.5 pr-3 text-right whitespace-nowrap tabular-nums">{r.direction === null ? `? ${money(r.amount)}` : money(r.direction === "in" ? r.amount : -r.amount, true)}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    </details>
    {#if how}
      <div class="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground">
        <span class="min-w-0 break-words">How zanto read this: {how}.{read.unusedColumns.length ? ` Not used: ${read.unusedColumns.map((i) => read.columns[i]).join(", ")}.` : ""}</span>
        <Button variant="outline" size="xs" onclick={() => (changing = true)}>Change…</Button>
        {#if read.layoutId !== null}<Button variant="ghost" size="xs" onclick={forget}>Forget for this account</Button>{/if}
      </div>
    {/if}
  {/if}
</section>
