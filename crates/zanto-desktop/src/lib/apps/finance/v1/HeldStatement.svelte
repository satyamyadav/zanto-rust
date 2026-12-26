<script lang="ts">
  import { onMount } from "svelte";
  import { ipc } from "$lib/ipc";
  import { formatCurrency } from "../format";
  import EditSheet from "../EditSheet.svelte";
  import { Button } from "$lib/components/ui/button";
  import Pencil from "@lucide/svelte/icons/pencil";
  import Plus from "@lucide/svelte/icons/plus";
  import { inputClass, type Statement, type StatementRow } from "./statements";

  let { id, onClose }: { id: number; onClose: (finished?: Statement) => void } = $props();

  let s = $state<Statement | null>(null);
  let error = $state<string | null>(null);
  let busy = $state(false);
  let confirming = $state<"accept" | "discard" | null>(null);

  const money = (v: number | null | undefined) => formatCurrency(v ?? undefined, s?.currency);
  const broken = $derived(s?.check === "held");

  async function call(action: string, args: Record<string, unknown>): Promise<any> {
    busy = true;
    error = null;
    try {
      return await ipc.runAppAction("finance", action, args);
    } catch (e) {
      error = `${e}`;
    } finally {
      busy = false;
    }
  }

  onMount(async () => {
    try {
      s = await ipc.queryApp("finance", "statement", { id });
    } catch (e) {
      error = `${e}`;
    }
  });

  async function change(action: string, args: Record<string, unknown>): Promise<boolean> {
    const next = await call(action, args);
    if (next) s = next;
    return !!next;
  }

  async function finish(accept: boolean) {
    const done = await call("finish_statement", { id, accept });
    if (done) onClose(done);
  }

  async function discard() {
    if (await call("discard_statement", { id })) onClose();
  }

  // ── Correct or add a row ────────────────────────────────────────────────────
  let open = $state(false);
  let row = $state<StatementRow | null>(null); // null = new
  let after = $state<number | null>(null);
  let date = $state("");
  let description = $state("");
  let amount = $state<number | null>(null);
  let direction = $state("");

  function edit(r: StatementRow) {
    [row, date, description, amount, direction] = [r, r.date, r.description, r.amount, r.direction ?? ""];
    error = null;
    open = true;
  }
  function add(r: StatementRow) {
    [row, after, date, description, amount, direction] = [null, r.id, r.date, "", null, "out"];
    error = null;
    open = true;
  }
  async function save() {
    const values = { date, description, amount, direction };
    const ok = row
      ? await change("fix_statement_row", { id: row.id, ...values })
      : await change("add_statement_row", { id, after, ...values });
    if (ok) open = false;
  }
</script>

<div class="space-y-4">
  <div class="flex items-center gap-2">
    <div class="min-w-0 flex-1">
      <div class="truncate text-sm font-medium">{s?.file ?? ""}</div>
      <div class="text-xs text-muted-foreground">{s ? `${s.account} · ${s.start} to ${s.end}` : ""}</div>
    </div>
    <Button variant="ghost" size="sm" onclick={() => onClose()}>Back</Button>
  </div>

  {#if error && !open}
    <div role="alert" class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-sm text-destructive">{error}</div>
  {/if}

  {#if s}
    <div role="status" class={["rounded-md px-3 py-2 text-sm", broken ? "bg-amber-50 text-amber-800 dark:bg-amber-950/30 dark:text-amber-300" : "bg-success/15"].join(" ")}>
      {#if !broken}
        The balance now adds up. Nothing is in your totals until you add it.
      {:else if s.break?.row == null}
        The rows end at {money(s.break?.expected)}, but the closing balance is {money(s.break?.printed)}. A row may be missing or wrong.
      {:else if s.break?.expected == null}
        The marked row doesn't say if money came in or went out. Edit it to choose.
      {:else}
        The balance stops adding up at the marked row. It should be {money(s.break.expected)}, but the statement says {money(s.break.printed)}.
        Check the marked row, and if a row before it is missing.
      {/if}
    </div>

    <div class="overflow-x-auto rounded-lg border border-border bg-card">
      <table class="w-full border-collapse text-sm">
        <thead>
          <tr class="border-b border-border text-left text-xs text-muted-foreground">
            <th class="px-3 py-1.5 font-medium">Transaction</th>
            <th class="px-3 py-1.5 text-right font-medium">Amount</th>
          </tr>
        </thead>
        <tbody>
          {#each s.rows as r (r.id)}
            {@const marked = r.id === s.break?.row_id}
            <tr
              class={["border-b align-top border-border/50", marked ? "bg-amber-50 dark:bg-amber-950/30" : "", r.ignored ? "text-muted-foreground line-through" : ""].join(" ")}
              aria-current={marked ? "true" : undefined}
            >
              <td class="px-3 py-1.5">
                <div class="text-xs tabular-nums text-muted-foreground">{r.date}</div>
                <div class="break-words">{r.description}</div>
                {#if r.added}
                  <div class="text-xs text-muted-foreground">Added by you</div>
                {:else if r.changed}
                  <div class="text-xs text-muted-foreground">
                    In the file: {r.printed.date}, {r.printed.description}, {r.printed.direction === "out" ? "−" : ""}{money(r.printed.amount)}
                  </div>
                {/if}
                <div class="-ml-2 flex items-center">
                  <Button variant="ghost" size="sm" disabled={busy} onclick={() => edit(r)} aria-label="Edit row"><Pencil class="size-3.5" /></Button>
                  <Button variant="ghost" size="sm" disabled={busy} onclick={() => add(r)} aria-label="Add a row below"><Plus class="size-3.5" /></Button>
                  <Button variant="ghost" size="sm" disabled={busy} onclick={() => change("fix_statement_row", { id: r.id, ignored: !r.ignored })}>
                    {r.ignored ? "Use" : "Ignore"}
                  </Button>
                </div>
              </td>
              <td class="whitespace-nowrap px-3 py-1.5 text-right tabular-nums">
                {r.direction === null ? "?" : r.direction === "out" ? "−" : "+"}{money(r.amount)}
                {#if r.balance !== null}
                  <div class="text-xs text-muted-foreground">Balance {money(r.balance)}</div>
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>

    {#if confirming}
      <div class="space-y-2 rounded-md border border-border p-3 text-sm">
        <div>
          {confirming === "accept"
            ? "The balance doesn't add up, so your totals may be wrong. Add these rows anyway?"
            : "This removes the statement and your corrections. You can import the file again."}
        </div>
        <div class="flex gap-2">
          <Button size="sm" variant="destructive" disabled={busy} onclick={() => (confirming === "accept" ? finish(true) : discard())}>
            {confirming === "accept" ? "Add anyway" : "Discard"}
          </Button>
          <Button size="sm" variant="ghost" onclick={() => (confirming = null)}>Cancel</Button>
        </div>
      </div>
    {:else}
      <div class="flex items-center gap-2">
        {#if broken}
          <Button variant="outline" size="sm" disabled={busy} onclick={() => (confirming = "accept")}>Accept anyway</Button>
        {:else}
          <Button size="sm" disabled={busy} onclick={() => finish(false)}>Add to my transactions</Button>
        {/if}
        <Button variant="ghost" size="sm" disabled={busy} onclick={() => (confirming = "discard")}>Discard statement</Button>
      </div>
    {/if}
  {/if}
</div>

<EditSheet bind:open title={row ? "Correct row" : "Add a missing row"} onSave={save} canSave={!!date && !!amount && !!direction} saving={busy} {error}>
  <div class="space-y-4">
    <label class="block space-y-1">
      <span class="text-xs font-medium text-muted-foreground">Date</span>
      <input class={inputClass} type="date" bind:value={date} />
    </label>
    <label class="block space-y-1">
      <span class="text-xs font-medium text-muted-foreground">Description</span>
      <input class={inputClass} bind:value={description} />
    </label>
    <label class="block space-y-1">
      <span class="text-xs font-medium text-muted-foreground">Amount</span>
      <input class={inputClass} type="number" min="0" step="any" bind:value={amount} />
    </label>
    <label class="block space-y-1">
      <span class="text-xs font-medium text-muted-foreground">Direction</span>
      <select class={inputClass} bind:value={direction}>
        <option value="" disabled>Choose</option>
        <option value="out">Money out</option>
        <option value="in">Money in</option>
      </select>
    </label>
  </div>
</EditSheet>
