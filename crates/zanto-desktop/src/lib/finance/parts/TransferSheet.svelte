<script lang="ts">
  import { untrack } from "svelte";
  import Sheet from "$lib/components/Sheet.svelte";
  import { Input } from "$lib/components/ui/input";
  import { ipc, type Account, type Tx } from "$lib/ipc";
  import { live } from "$lib/stores/live.svelte";
  import { act } from "./act";
  import { plusDays } from "./days";
  import Field from "./Field.svelte";
  import { AMOUNT_HINT, parseAmount } from "./money";
  import PaymentLine from "./PaymentLine.svelte";
  import Select from "./Select.svelte";
  import { hasPayments } from "./words";

  /** Says where a payment went, or came from. `due`: an account whose balance is to be typed now. */
  let { tx, accounts, onclosed }: { tx: Tx; accounts: Account[]; onclosed: (due?: { account: { id: number; name: string }; out: boolean }) => void } = $props();

  // svelte-ignore state_referenced_locally
  const out = tx.direction === "out";
  // svelte-ignore state_referenced_locally
  const others = accounts.filter((a) => a.id !== tx.accountId && !a.closed);

  let open = $state(true);
  let due: { id: number; name: string } | undefined;
  $effect(() => {
    if (!open) untrack(() => onclosed(due && { account: due, out }));
  });
  /** The id of a payment, "account" or "outside". */
  let choice = $state<number | "account" | "outside" | null>(null);
  let accountId = $state<number | null>(null);
  let arrived = $state("");

  const target = $derived(others.find((a) => a.id === accountId));
  // A deposit or investment gets no payment, so nothing is asked about what arrives.
  const typedOnly = $derived(!!target && !hasPayments(target));
  const foreign = $derived(!!target && !typedOnly && target.currency !== tx.currency);
  const amount = $derived(target ? parseAmount(arrived, target.currency) : null);
  const canSave = $derived(choice !== null && (choice !== "account" || (!!target && (!foreign || (amount ?? 0) > 0))));

  /** The nearest days first. In another currency the amount can't be compared. */
  const matching = live(async () => {
    const days = { from: plusDays(tx.date, -7), to: plusDays(tx.date, 7) };
    const { rows } = await ipc.financeQuery("transactions", { filter: { ...days, kind: out ? "in" : "out", excluded: false }, offset: 0, limit: 10_000 });
    const far = (t: Tx) => Math.abs(Date.parse(t.date) - Date.parse(tx.date));
    const same = (t: Tx) => Number(t.currency === tx.currency);
    return rows
      .filter((t) => t.accountId !== tx.accountId && (t.currency !== tx.currency || t.amount === tx.amount))
      .sort((a, b) => same(b) - same(a) || far(a) - far(b))
      .slice(0, 5);
  });

  async function save() {
    const id = tx.id;
    const args =
      choice === "outside" ? { id, outside: true as const }
      : choice === "account" ? { id, accountId: accountId!, ...(foreign && { otherAmount: amount! }) }
      : { id, otherId: choice! };
    const done = await act("link_transfer", args, "Saved as a transfer. It counts neither as income nor as spending.");
    due = done.typeBalanceOf;
  }
  const row = "flex cursor-pointer items-start gap-3 rounded-lg border p-3 has-checked:border-ring has-checked:bg-accent/50 has-focus-visible:ring-2 has-focus-visible:ring-ring";
</script>

<Sheet bind:open title={out ? "Where did it go?" : "Where did it come from?"} changed={choice !== null} {canSave} saveLabel="Save as transfer" onsave={save}>
  <div class="space-y-4">
    <div class="flex rounded-lg bg-muted p-3"><PaymentLine payment={tx} code={!!matching.data?.some((t) => t.currency !== tx.currency)} /></div>

    <fieldset class="space-y-2">
      <legend class="mb-2 font-medium">{out ? "It went to" : "It came from"}</legend>
      {#each matching.data ?? [] as t (t.id)}
        <label class={row}>
          <input type="radio" class="mt-1 accent-primary dark:scheme-dark" value={t.id} bind:group={choice} />
          <PaymentLine payment={t} code={t.currency !== tx.currency} />
        </label>
      {/each}
      {#if matching.data?.length === 0}
        <p class="text-muted-foreground">No payment within a week fits this one.</p>
      {/if}
      {#if matching.error}<p role="alert" class="text-destructive-soft-foreground">{matching.error}</p>{/if}
      {#if others.length}
        <label class={row}>
          <input type="radio" class="mt-1 accent-primary dark:scheme-dark" value="account" bind:group={choice} />
          <span><span class="block">Another account of mine</span><span class="block text-xs text-muted-foreground">{typedOnly || !others.some(hasPayments) ? "You type its balance yourself" : "zanto adds the other side there"}</span></span>
        </label>
        {#if choice === "account"}
          <div class="space-y-3 pl-8">
            <Field label="Which account?">
              <Select bind:value={accountId}>
                {#if accountId === null}<option value={null} disabled>Choose an account</option>{/if}
                {#each others as a (a.id)}<option value={a.id}>{a.name}{a.currency === tx.currency ? "" : ` (${a.currency})`}</option>{/each}
              </Select>
            </Field>
            {#if foreign}
              <Field label="{out ? 'How much arrived' : 'How much was sent'} ({target!.currency})?" error={arrived.trim() && !amount && AMOUNT_HINT}>
                <Input bind:value={arrived} inputmode="decimal" autocomplete="off" class="text-right tabular-nums" />
              </Field>
            {/if}
          </div>
        {/if}
      {/if}
      <label class={row}>
        <input type="radio" class="mt-1 accent-primary dark:scheme-dark" value="outside" bind:group={choice} />
        <span><span class="block">{out ? "A place" : "From a place"} that isn't in zanto</span><span class="block text-xs text-muted-foreground">For example an account you don't keep here</span></span>
      </label>
    </fieldset>
  </div>
</Sheet>
