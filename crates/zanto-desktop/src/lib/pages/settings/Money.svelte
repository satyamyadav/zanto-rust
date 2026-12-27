<script lang="ts" module>
  /** What was typed, or null if it is no amount above 0. The last separator with as many digits as
   * the currency can have after it is the decimal one. */
  export function readAmount(text: string, currency: string): number | null {
    const options = { style: "currency", currency } as const;
    const digits = new Intl.NumberFormat("en", options).resolvedOptions().maximumFractionDigits ?? 2;
    // With three digits "1,234" could be both, so only the Mac's own decimal sign counts.
    const own = new Intl.NumberFormat().formatToParts(0.5).find((p) => p.type === "decimal")?.value;
    const mark = digits === 3 && own ? `[${own}]` : "[.,]";
    const fraction = digits ? `(?:(${mark})(\\d{1,${digits}}))?` : "()()";
    const parts = text.replace(/[\s'’]/g, "").match(new RegExp(`^(\\d+|\\d{1,3}(?:([.,])\\d{3}(?:\\2\\d{3})*))${fraction}$`));
    if (!parts || (parts[2] && parts[2] === parts[3])) return null;
    return Number(`${parts[1].replace(/[.,]/g, "")}.${parts[4] || 0}`) || null;
  }

  const OFTEN = ["USD", "EUR", "GBP", "INR", "AED", "SAR", "QAR", "KWD", "BHD", "OMR", "CAD", "AUD", "CHF", "JPY"];
  const names = new Intl.DisplayNames("en", { type: "currency" });
  const ALL = Intl.supportedValuesOf("currency").filter((code) => !OFTEN.includes(code));
</script>

<script lang="ts">
  import Loaded from "$lib/components/Loaded.svelte";
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { amount } from "$lib/format";
  import { ipc } from "$lib/ipc";
  import { confirm } from "$lib/stores/confirm.svelte";
  import { clearDraft, draft } from "$lib/stores/drafts.svelte";
  import { live } from "$lib/stores/live.svelte";
  import { nav } from "$lib/stores/nav.svelte";
  import ChevronDown from "@lucide/svelte/icons/chevron-down";
  import Group from "./Group.svelte";
  import Row from "./Row.svelte";

  const money = live(() => ipc.financeQuery("money_settings"), "finance");

  type Run = (act: () => Promise<unknown>) => Promise<void>;

  async function changeCurrency(select: HTMLSelectElement, saved: string | null, run: Run) {
    const currency = select.value;
    // Until it is saved, the old one is shown.
    select.value = saved ?? "";
    const question = {
      title: `Change the main currency to ${currency}?`,
      body: "Your monthly income and the exchange rates you typed will be removed. You can type them again.",
      action: `Change to ${currency}`,
    };
    if (saved && !(await confirm(question))) return;
    await run(() => ipc.financeAction("save_money_settings", { currency }));
  }

  // ── Income ──
  const INCOME = "settings:income";
  const income = $derived.by(() => {
    const { currency, monthlyIncome } = money.data ?? {};
    return currency && monthlyIncome ? amount(monthlyIncome, currency) : "";
  });
  let form = $derived(draft(INCOME, { text: income }));
  let wrong = $state(false);
  /** Enter sends the form and also reports a change. */
  let sending: string | null = null;

  async function saveIncome(e: Event, currency: string, run: Run) {
    e.preventDefault();
    const text = form.value.text.trim();
    const monthlyIncome = text ? readAmount(text, currency) : null;
    wrong = !!text && monthlyIncome === null;
    if (wrong || !form.changed || sending === text) return;
    await run(async () => {
      sending = text;
      try {
        await ipc.financeAction("save_money_settings", { monthlyIncome });
      } finally {
        sending = null;
      }
      // More was typed meanwhile: that is saved next.
      if (form.value.text.trim() !== text) return;
      clearDraft(INCOME);
      form = draft(INCOME, { text: monthlyIncome ? amount(monthlyIncome, currency) : "" });
    });
  }
</script>

<Loaded from={money}>
  {#snippet children({ currency })}
    <Group>
      <Row title="Main currency" hint="Totals and budgets start with it.">
        {#snippet children(run, label)}
          <div class="relative w-60 max-w-full">
            <select
              aria-labelledby={label}
              class="h-8 w-full appearance-none rounded-lg border border-input bg-card pr-8 pl-2.5 outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50"
              value={currency ?? ""}
              onchange={(e) => changeCurrency(e.currentTarget, currency, run)}
            >
              {#if !currency}<option value="" disabled>Choose…</option>{/if}
              {#each [OFTEN, ALL] as codes}
                <optgroup label={codes === OFTEN ? "Often used" : "All others"}>
                  {#each codes as code (code)}<option value={code}>{code} · {names.of(code)}</option>{/each}
                </optgroup>
              {/each}
            </select>
            <ChevronDown class="pointer-events-none absolute top-2 right-2 size-4 text-muted-foreground" />
          </div>
        {/snippet}
      </Row>
      <Row
        title="Monthly income"
        hint={currency
          ? "What you usually earn in a month. The Overview needs it to say what is left to spend. Empty: it isn't shown."
          : "Choose the main currency first."}
      >
        {#snippet children(run, label)}
          {#if currency}
            <form class="space-y-1" onsubmit={(e) => saveIncome(e, currency, run)} novalidate>
              <div class="flex items-center gap-2">
                <Input
                  bind:value={form.value.text}
                  aria-labelledby={label}
                  aria-invalid={wrong}
                  aria-describedby={wrong ? "income-wrong" : undefined}
                  inputmode="decimal"
                  autocomplete="off"
                  class="w-40 bg-card text-right text-sm tabular-nums"
                  onchange={(e) => saveIncome(e, currency, run)}
                />
                <span class="w-10 text-muted-foreground">{currency}</span>
              </div>
              {#if wrong}
                <p id="income-wrong" role="alert" class="text-destructive-soft-foreground">
                  Type an amount like {amount(2600, currency)}
                </p>
              {/if}
            </form>
          {/if}
        {/snippet}
      </Row>
      <Row title="Categories" hint="Rename, merge or delete them, and choose what always belongs to a shop.">
        <Button variant="outline" onclick={() => nav.go({ kind: "categories" })}>Open categories</Button>
      </Row>
    </Group>
  {/snippet}
</Loaded>
