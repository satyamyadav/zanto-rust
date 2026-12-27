<script lang="ts">
  import { onMount } from "svelte";
  import { ipc } from "$lib/ipc";
  import { formatCurrency } from "../format";
  import { Button } from "$lib/components/ui/button";
  import Upload from "@lucide/svelte/icons/upload";
  import StatementChoices from "./StatementChoices.svelte";
  import HeldStatement from "./HeldStatement.svelte";
  import ReviewList from "./ReviewList.svelte";
  import { inputClass, qualityNotes, STATUS, type Choices, type Match, type Quality, type ReadResult, type Statement, type StatementInfo } from "./statements";

  // Shows what a statement added to the ledger.
  let { onView }: { onView?: (statement: { id: number; file: string }) => void } = $props();

  type Account = { id: number; name: string; currency: string };
  type Item = {
    path: string;
    account: number;
    choices: Choices;
    password: string;
    result: ReadResult | null;
    error: string | null;
    busy: boolean;
    done: boolean;
  };

  let accounts = $state<Account[]>([]);
  let statements = $state<StatementInfo[]>([]);
  let matches = $state<Match[]>([]);
  let quality = $state<Quality>();
  let items = $state<Item[]>([]);
  let account = $state<number | null>(null);
  let reviewing = $state<number | null>(null);
  let error = $state<string | null>(null);
  let importing = $state(false);
  // Statements whose opening balance differs from the one the user typed.
  let openings = $state<{ id: number; account: string; opening: number | null; currency: string }[]>([]);

  const ready = $derived(items.filter((i) => !i.done && !i.busy && i.result?.status));
  const reading = $derived(items.some((i) => i.busy));
  const name = (path: string) => path.split(/[\\/]/).pop();

  async function load() {
    try {
      accounts = (await ipc.old.query("accounts"))?.accounts ?? [];
      account ??= accounts[0]?.id ?? null;
      statements = (await ipc.old.query("statements"))?.statements ?? [];
      ({ matches, quality } = await ipc.old.query("reviews"));
    } catch (e) {
      error = `${e}`;
    }
  }
  onMount(() => {
    const loaded = load();
    const un = ipc.onFileDrop((paths) => loaded.then(() => take(() => ipc.acceptDropped(paths))));
    return () => void un.then((stop) => stop());
  });

  async function run(item: Item, command: typeof ipc.old.previewStatement) {
    item.busy = true;
    item.error = null;
    try {
      item.result = await command(item.path, item.account, $state.snapshot(item.choices), item.password || null);
    } catch (e) {
      item.error = `${e}`;
    } finally {
      item.busy = false;
    }
  }

  async function add(paths: string[]) {
    if (account === null) {
      error ??= "Create an account first, in the Accounts tab.";
      return;
    }
    error = null;
    // A file imported earlier is read again, in place of its old result.
    const fresh = paths.filter((path) => !items.some((i) => i.path === path && !i.done));
    items = items.filter((i) => !fresh.includes(i.path));
    const first = items.length;
    for (const path of new Set(fresh)) {
      items.push({ path, account, choices: {}, password: "", result: null, error: null, busy: false, done: false });
    }
    for (const item of items.slice(first)) await run(item, ipc.old.previewStatement);
  }

  async function take(files: typeof ipc.pickFiles) {
    try {
      await add((await files()).map((f) => f.path));
    } catch (e) {
      error = `${e}`;
    }
  }

  function askOpening(s: { id: number; asks_opening?: boolean; account: string; opening: number | null; currency: string }) {
    if (s.asks_opening) openings.push({ id: s.id, account: s.account, opening: s.opening, currency: s.currency });
  }

  async function importAll() {
    importing = true;
    // Oldest first: each statement is compared with the one before it.
    const list = [...ready].sort((a, b) => a.result!.start.localeCompare(b.result!.start));
    for (const item of list) {
      await run(item, ipc.old.importStatement);
      const r = item.result;
      if (item.error || !r?.statement_id) continue;
      item.done = true;
      item.password = "";
      askOpening({ ...r, id: r.statement_id });
    }
    importing = false;
    await load();
  }

  async function useOpening(id: number, use: boolean) {
    try {
      if (use) await ipc.old.action("use_statement_opening", { id });
      openings = openings.filter((o) => o.id !== id);
    } catch (e) {
      error = `${e}`;
    }
  }

  async function closeReview(finished?: Statement) {
    const id = reviewing;
    reviewing = null;
    if (finished) askOpening(finished);
    items = items.filter((i) => i.result?.statement_id !== id);
    await load();
  }
</script>

{#if reviewing !== null}
  <HeldStatement id={reviewing} onClose={closeReview} />
{:else}
  <div class="space-y-4">
    {#if error}
      <div role="alert" class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-sm text-destructive">{error}</div>
    {/if}

    <div class="space-y-3 rounded-xl border-2 border-dashed border-border p-6">
      <div class="font-display text-base font-semibold">Import statements</div>
      <p class="text-sm text-muted-foreground">
        Choose PDF, CSV or Excel files from your bank or card, or drop them here. They are read on this computer and kept
        in its database, which is not encrypted.
      </p>
      {#if accounts.length}
        <div class="flex items-end gap-2">
          <label class="block flex-1 space-y-1">
            <span class="text-xs font-medium text-muted-foreground">Account of these files</span>
            <select class={inputClass} bind:value={account}>
              {#each accounts as a (a.id)}<option value={a.id}>{a.name} ({a.currency})</option>{/each}
            </select>
          </label>
          <Button size="sm" onclick={() => take(ipc.pickFiles)} disabled={reading || importing}><Upload class="size-4" /> Choose files</Button>
        </div>
      {:else}
        <p class="text-sm text-destructive">Create an account first, in the Accounts tab.</p>
      {/if}
    </div>

    {#if matches.length}
      <ReviewList {matches} waiting={quality?.matches_waiting ?? matches.length} onChange={load} />
    {/if}

    {#each openings as o (o.id)}
      <div class="space-y-2 rounded-md border border-border p-3 text-sm">
        <div>
          {o.account}: this statement starts with {formatCurrency(o.opening ?? undefined, o.currency)}, which is not the opening
          balance you have now. Use the statement's?
        </div>
        <div class="flex gap-2">
          <Button size="sm" onclick={() => useOpening(o.id, true)}>Use the statement's</Button>
          <Button size="sm" variant="ghost" onclick={() => useOpening(o.id, false)}>Keep mine</Button>
        </div>
      </div>
    {/each}

    {#each items as item (item.path + item.account)}
      {@const r = item.result}
      <section class="space-y-3 rounded-lg border border-border bg-card p-4" aria-label={name(item.path)}>
        <div class="flex items-center gap-2 text-sm">
          <span class="min-w-0 flex-1 truncate font-medium">{name(item.path)}</span>
          {#if item.busy}
            <span class="text-muted-foreground">Reading…</span>
          {:else if r?.status}
            <span class="text-muted-foreground">{STATUS[r.status]}</span>
          {/if}
          {#if !item.busy && !importing}
            <Button variant="ghost" size="sm" onclick={() => (items = items.filter((i) => i !== item))}>{item.done ? "Hide" : "Remove"}</Button>
          {/if}
        </div>

        {#if item.error}
          <div role="alert" class="text-sm text-destructive">{item.error}</div>
        {:else if r?.problem}
          <div role="alert" class="text-sm text-destructive">Not imported: {r.problem.text}.</div>
          {#if r.problem.code === "password_needed" || r.problem.code === "wrong_password"}
            <form class="flex items-end gap-2" onsubmit={(e) => { e.preventDefault(); run(item, ipc.old.previewStatement); }}>
              <label class="block flex-1 space-y-1">
                <span class="text-xs font-medium text-muted-foreground">Password (used once, not saved)</span>
                <input class={inputClass} type="password" autocomplete="off" bind:value={item.password} />
              </label>
              <Button size="sm" type="submit" disabled={!item.password || item.busy}>Open</Button>
            </form>
          {/if}
        {:else if r && r.asks.length}
          {#key r}
            <StatementChoices
              result={r}
              given={item.choices}
              busy={item.busy}
              onAnswer={(c) => { item.choices = c; run(item, ipc.old.previewStatement); }}
            />
          {/key}
        {:else if r?.status}
          <div class="text-sm text-muted-foreground">
            {r.row_count} transaction{r.row_count === 1 ? "" : "s"}, {r.start} to {r.end}. In {formatCurrency(r.money_in, r.currency)}, out {formatCurrency(r.money_out, r.currency)}.
            {#if r.closing !== null}Balance at the end: {formatCurrency(r.closing, r.currency)}.{/if}
          </div>
          {#if r.status === "held"}
            <div class="text-sm">
              {item.done ? "Kept out of your totals until you review it." : "The balance doesn't add up. It will be kept out of your totals until you review it."}
            </div>
            {#if item.done}
              <Button size="sm" onclick={() => (reviewing = r.statement_id!)}>Review</Button>
            {/if}
          {:else if item.done}
            <div class="text-sm">
              Added to {r.account}.
              {#if r.already_there}{r.already_there} of them were there already and count once.{/if}
              {#if r.to_review}{r.to_review === 1 ? "1 pair needs" : `${r.to_review} pairs need`} your review.{/if}
            </div>
            <Button size="sm" onclick={() => onView?.({ id: r.statement_id!, file: name(item.path) ?? "" })}>View transactions</Button>
          {:else}
            {#if r.status === "unverified"}
              <div class="text-sm">There is no balance to compare with, so check these rows yourself.</div>
            {:else if !r.opening_confirmed}
              <div class="text-sm">The file has no opening balance, so an error in the first row can't be noticed.</div>
            {/if}
            <table class="w-full text-xs">
              <tbody>
                {#each r.rows as row, i (i)}
                  <tr class="border-b border-border/50">
                    <td class="whitespace-nowrap py-1 pr-2 tabular-nums">{row.date}</td>
                    <td class="py-1 pr-2">{row.description}</td>
                    <td class="whitespace-nowrap py-1 text-right tabular-nums">{row.direction === "out" ? "−" : "+"}{formatCurrency(row.amount, r.currency)}</td>
                  </tr>
                {/each}
              </tbody>
            </table>
          {/if}
        {/if}
      </section>
    {/each}

    {#if ready.length}
      <Button onclick={importAll} disabled={importing || reading}>
        {importing ? "Importing…" : ready.length === 1 ? "Import" : `Import ${ready.length} files`}
      </Button>
    {/if}

    {#if statements.length}
      <div class="rounded-lg border border-border bg-card">
        <div class="border-b border-border px-4 py-2 text-sm font-medium">Imported statements</div>
        {#each statements as s (s.id)}
          <div class="flex items-center gap-3 border-b border-border/50 px-4 py-2 text-sm last:border-0">
            <div class="min-w-0 flex-1">
              <div class="truncate">{s.file}</div>
              <div class="text-xs text-muted-foreground">{s.account} · {s.start} to {s.end} · {STATUS[s.status]}</div>
            </div>
            {#if s.status === "held"}
              <Button variant="outline" size="sm" onclick={() => (reviewing = s.id)}>Review</Button>
            {:else}
              <Button variant="outline" size="sm" aria-label={`View transactions of ${s.file}`} onclick={() => onView?.(s)}>View transactions</Button>
            {/if}
          </div>
        {/each}
      </div>
      {#each qualityNotes(quality && { ...quality, matches_waiting: 0, held_statements: 0, unverified_statements: 0 }) as note (note)}
        <p class="text-sm">{note}</p>
      {/each}
      <p class="text-xs text-muted-foreground">
        The balance check can't notice a wrong date or description, or two errors that cancel out.
      </p>
    {/if}
  </div>
{/if}
