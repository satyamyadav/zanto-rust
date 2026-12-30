<script lang="ts">
  import Sheet from "$lib/components/Sheet.svelte";
  import { Input } from "$lib/components/ui/input";
  import { amount, day } from "$lib/format";
  import { ipc, type Account } from "$lib/ipc";
  import { clearDraft, draft } from "$lib/stores/drafts.svelte";
  import { live } from "$lib/stores/live.svelte";
  import { act } from "./act";
  import { isDay, today } from "./days";
  import Field from "./Field.svelte";
  import { AMOUNT_HINT, parseAmount } from "./money";
  import { some } from "./words";

  /** A new balance of a deposit or investment. Mount it again for the next account. */
  let { account: opened }: { account: Account } = $props();

  // As it is now: another change may have been made while this is open.
  const now = live(async () => (await ipc.financeQuery("accounts")).accounts.find((a) => a.id === opened.id), "finance");
  const account = $derived(now.data ?? opened);

  // svelte-ignore state_referenced_locally
  const key = `balance:${opened.id}`;
  const form = draft(key, { balance: "", date: today() });
  let open = $state(true);
  const typed = $derived(parseAmount(form.value.balance, account.currency));

  const known = $derived.by(() => {
    const { balance, balanceDate, currency, transfers } = account;
    const after = transfers ? some(transfers, "transfer") : "";
    if (!balanceDate) return after ? `No balance yet. It has ${after}.` : "No balance yet.";
    const value = amount(balance, currency, { code: true });
    return after ? `zanto has ${value}: your balance of ${day(balanceDate)} and ${after} after it.` : `Last: ${value} on ${day(balanceDate)}`;
  });

  async function save() {
    const { id, name, type, currency, balanceDate: latest } = account;
    const { date } = form.value;
    // An earlier day changes nothing that is on the screen, so the line says so.
    const text = latest && date < latest ? `Saved the balance of ${name} on ${day(date)}. Its latest balance is still the one of ${day(latest)}.` : `Saved the balance of ${name}`;
    await act("save_account", { id, name, type, currency, balance: { amount: typed!, date } }, text);
    clearDraft(key);
  }
</script>

<Sheet
  bind:open
  title={account.balanceDate ? "Change balance" : "Type the balance"}
  changed={form.changed}
  canSave={typed !== null && isDay(form.value.date) && form.value.date <= today()}
  onsave={save}
  ondiscard={() => clearDraft(key)}
>
  <div class="space-y-4">
    <div class="rounded-lg bg-muted px-3 py-2">
      <div class="font-medium break-words">{account.name}</div>
      <p class="text-muted-foreground tabular-nums">{known}</p>
    </div>
    <div class="grid grid-cols-2 gap-3">
      <Field label="What it is worth ({account.currency})" error={form.value.balance.trim() && typed === null && AMOUNT_HINT}>
        <Input bind:value={form.value.balance} inputmode="decimal" autocomplete="off" class="text-right tabular-nums" />
      </Field>
      <Field label="On" hint="Includes every transfer up to this day." error={form.value.date > today() && "This day is still to come."}>
        <Input type="date" max={today()} bind:value={form.value.date} />
      </Field>
    </div>
  </div>
</Sheet>
