<script lang="ts">
  import { onMount } from "svelte";
  import { ipc } from "$lib/ipc";
  import { formatCurrency } from "../format";
  import AiEditButton from "../AiEditButton.svelte";
  import EditSheet from "../EditSheet.svelte";
  import { inputClass, qualityNotes, type Quality } from "./statements";
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import Pencil from "@lucide/svelte/icons/pencil";
  import Plus from "@lucide/svelte/icons/plus";

  type Account = {
    id: number;
    name: string;
    type: string;
    currency: string;
    opening_balance: number;
    balance: number;
  };

  let accounts = $state<Account[]>([]);
  type Rate = { from: string; rate: number; date: string };
  let mainCurrency = $state("");
  let rates = $state<Rate[]>([]);
  // Everything in the main currency; null until every rate is typed.
  let combined = $state<{ currency: string; total: number; rates: Rate[] } | null>(null);
  let quality = $state<Quality>();
  let error = $state<string | null>(null);
  let loading = $state(false);
  let editing = $state(false);

  // One total per currency: different currencies are never added together.
  const netWorth = $derived.by(() => {
    const totals = new Map<string, number>();
    for (const a of accounts) totals.set(a.currency, (totals.get(a.currency) ?? 0) + a.balance);
    return [...totals];
  });

  function show(r: any) {
    accounts = r?.accounts ?? [];
    mainCurrency = r?.main_currency ?? "";
    rates = r?.rates ?? [];
    combined = r?.combined ?? null;
    quality = r?.quality;
  }

  async function saveRate(from: string, rate: number) {
    error = null;
    try {
      show(await ipc.runAppAction("finance", "save_rate", { from, rate: Number.isNaN(rate) ? null : rate }));
    } catch (e) {
      error = `${e}`;
    }
  }

  async function load() {
    loading = true;
    error = null;
    try {
      show(await ipc.queryApp("finance", "accounts"));
    } catch (e) {
      error = `${e}`;
    } finally {
      loading = false;
    }
  }
  onMount(load);

  // ── Account editor overlay ──────────────────────────────────────────────────
  let sheetOpen = $state(false);
  let sheetError = $state<string | null>(null);
  let editId = $state<number | null>(null); // null = new
  let fName = $state("");
  let fType = $state("checking");
  let fCurrency = $state("");
  let fOpening = $state<string | number>("");
  let saving = $state(false);

  const ACCOUNT_TYPES = ["checking", "savings", "credit", "cash", "investment"];
  const CURRENCIES = Intl.supportedValuesOf("currency");

  function openSheet(a?: Account) {
    editId = a?.id ?? null;
    fName = a?.name ?? "";
    fType = a?.type ?? "checking";
    fCurrency = a?.currency ?? accounts[0]?.currency ?? "USD";
    fOpening = a?.opening_balance ?? "";
    sheetError = null;
    sheetOpen = true;
  }

  const canSave = $derived(!!fName.trim());

  async function run(action: string, args: Record<string, unknown>) {
    saving = true;
    sheetError = null;
    try {
      await ipc.runAppAction("finance", action, args);
      sheetOpen = false;
      await load();
    } catch (e) {
      sheetError = `${e}`;
    } finally {
      saving = false;
    }
  }

  const save = () =>
    run("save_account", {
      id: editId,
      name: fName.trim(),
      type: fType,
      currency: fCurrency,
      opening_balance: Number(fOpening) || 0,
    });
</script>

<div class="space-y-4">
  <!-- Net worth headline -->
  <div class="flex items-start justify-between gap-3 rounded-lg border border-border bg-card p-4">
    <div>
      <div class="text-xs text-muted-foreground">Net worth</div>
      {#each netWorth as [currency, total] (currency)}
        <div class="mt-1 font-display text-3xl font-semibold tabular-nums">
          {formatCurrency(total, currency)}
        </div>
      {/each}
      {#if netWorth.length > 1 && mainCurrency}
        <div class="mt-3 space-y-2 text-sm">
          {#each netWorth.filter(([c]) => c !== mainCurrency) as [currency] (currency)}
            {@const known = rates.find((r) => r.from === currency)}
            <label class="flex flex-wrap items-center gap-2">
              1 {currency} =
              <input
                class={`${inputClass} !w-24`}
                type="number"
                min="0"
                step="any"
                value={known?.rate ?? null}
                onchange={(e) => saveRate(currency, e.currentTarget.valueAsNumber)}
                aria-label={`Rate of ${currency}`}
              />
              {mainCurrency}
              {#if known}<span class="text-xs text-muted-foreground">typed {known.date}</span>{/if}
            </label>
          {/each}
          {#if combined}
            <div class="font-medium">All together: about {formatCurrency(combined.total, combined.currency)}</div>
          {:else}
            <div class="text-xs text-muted-foreground">Type {netWorth.length > 2 ? "every rate" : "the rate"} to see one total.</div>
          {/if}
        </div>
      {/if}
      {#each qualityNotes(quality) as note (note)}
        <div class="mt-1 text-xs text-muted-foreground">{note}</div>
      {/each}
    </div>
    <div class="flex items-center gap-2">
      <Button
        variant={editing ? "default" : "outline"}
        size="sm"
        onclick={() => (editing = !editing)}
      >
        <Pencil class="size-3.5" /> Edit
      </Button>
      <Button size="sm" onclick={() => openSheet()}>
        <Plus class="size-3.5" /> Account
      </Button>
    </div>
  </div>

  {#if error}
    <div class="text-sm text-destructive">Something went wrong: {error}.</div>
  {/if}

  {#if loading}
    <div class="grid grid-cols-2 gap-3">
      {#each Array(2) as _, i (i)}
        <div class="h-24 animate-pulse rounded-lg border border-border bg-muted/40"></div>
      {/each}
    </div>
  {:else if accounts.length === 0}
    <div class="rounded-lg border border-dashed border-border p-4 text-sm text-muted-foreground">
      No accounts yet. Add one to get started.
    </div>
  {:else}
    <div class="grid grid-cols-2 gap-3">
      {#each accounts as a (a.id)}
        <div class="rounded-lg border border-border bg-card p-3">
          <div class="flex items-start justify-between gap-2">
            <div class="min-w-0">
              <div class="break-words text-sm font-medium">{a.name}</div>
              <div class="text-xs capitalize text-muted-foreground">{a.type}</div>
            </div>
            {#if editing}
              <div class="flex shrink-0 items-center gap-1.5">
                <button
                  type="button"
                  class="rounded-sm text-muted-foreground outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
                  onclick={() => openSheet(a)}
                  aria-label="Edit account"
                >
                  <Pencil class="size-3.5" />
                </button>
                <AiEditButton prompt="Add a new account" />
              </div>
            {/if}
          </div>
          <div
            class={[
              "mt-2 font-display text-xl font-semibold tabular-nums",
              a.balance < 0 ? "text-destructive" : "",
            ].join(" ")}
          >
            {formatCurrency(a.balance, a.currency)}
          </div>
        </div>
      {/each}
    </div>
  {/if}
</div>

<!-- Account editor overlay -->
<EditSheet bind:open={sheetOpen} title={editId === null ? "Add account" : "Edit account"} onSave={save} {canSave} {saving} error={sheetError}>
  <div class="space-y-4">
    <div class="flex items-center justify-between">
      <div class="text-xs text-muted-foreground">Name, type, currency and opening balance.</div>
      <AiEditButton prompt="Add a new account" size="md" />
    </div>
    <label class="block space-y-1">
      <span class="text-xs font-medium text-muted-foreground">Name</span>
      <Input bind:value={fName} placeholder="Checking" />
    </label>
    <label class="block space-y-1">
      <span class="text-xs font-medium text-muted-foreground">Type</span>
      <select
        class="h-9 w-full rounded-md border border-border bg-background px-2 text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring"
        bind:value={fType}
      >
        {#each ACCOUNT_TYPES as t (t)}
          <option value={t}>{t}</option>
        {/each}
      </select>
    </label>
    <label class="block space-y-1">
      <span class="text-xs font-medium text-muted-foreground">Currency</span>
      <select
        class="h-9 w-full rounded-md border border-border bg-background px-2 text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring"
        bind:value={fCurrency}
      >
        {#each CURRENCIES as c (c)}
          <option value={c}>{c}</option>
        {/each}
      </select>
    </label>
    <label class="block space-y-1">
      <span class="text-xs font-medium text-muted-foreground">Opening balance</span>
      <Input type="number" step="0.01" bind:value={fOpening} placeholder="0" />
    </label>
    {#if editId !== null}
      <Button variant="outline" size="sm" disabled={saving} onclick={() => run("delete_account", { id: editId })}>
        Delete account
      </Button>
    {/if}
  </div>
</EditSheet>
