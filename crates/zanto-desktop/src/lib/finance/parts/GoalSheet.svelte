<script lang="ts">
  import Sheet from "$lib/components/Sheet.svelte";
  import { Input } from "$lib/components/ui/input";
  import type { Account, Goal } from "$lib/ipc";
  import { clearDraft, draft } from "$lib/stores/drafts.svelte";
  import { act } from "./act";
  import { today } from "./days";
  import Field from "./Field.svelte";
  import { AMOUNT_HINT, amountText, parseAmount } from "./money";
  import Select from "./Select.svelte";

  let { goal, goals, accounts }: { goal?: Goal; goals: Goal[]; accounts: Account[] } = $props();

  let open = $state(true);
  // svelte-ignore state_referenced_locally
  const key = `goal:${goal?.id ?? "new"}`;
  // svelte-ignore state_referenced_locally
  const form = draft(key, {
    kind: goal?.kind ?? ("savings" as Goal["kind"]),
    name: goal?.name ?? "",
    accountId: goal?.accountId ?? null,
    target: goal ? amountText(goal.target, goal.currency) : "",
    date: goal?.targetDate ?? "",
  });
  const debt = $derived(form.value.kind === "debt");
  const account = $derived(accounts.find((a) => a.id === form.value.accountId));
  const currency = $derived(account?.currency ?? goal?.currency ?? accounts[0]?.currency ?? "USD");
  const typed = $derived(parseAmount(form.value.target, currency));
  const taken = $derived(goals.find((g) => g.accountId === form.value.accountId && g.id !== goal?.id && g.accountId !== null));
  const late = $derived(!!form.value.date && form.value.date <= today());

  /** What is owed today is where a debt begins. Payments added up without a balance don't say it. */
  function pickAccount() {
    if (debt && account && account.balanceDate !== null && account.balance < 0 && !form.value.target) form.value.target = amountText(-account.balance, account.currency);
  }
  async function save() {
    const { kind, name, accountId, date } = form.value;
    const args = { name: name.trim(), kind, accountId: accountId!, target: typed!, targetDate: date || null };
    await act("save_goal", goal ? { id: goal.id, ...args } : args, `Goal "${args.name}" saved`);
    clearDraft(key);
  }
</script>

<Sheet
  bind:open
  title={goal ? "Goal" : "Add a goal"}
  changed={form.changed}
  canSave={!!form.value.name.trim() && !!account && !taken && (typed ?? 0) > 0}
  saveLabel={goal ? "Save" : "Add"}
  onsave={save}
  ondiscard={() => clearDraft(key)}
>
  <div class="space-y-4">
    <Field label="What do you want to do?">
      <Select bind:value={form.value.kind}><option value="savings">Save up for something</option><option value="debt">Pay off a debt</option></Select>
    </Field>
    <Field label="Name"><Input bind:value={form.value.name} autocomplete="off" placeholder={debt ? "For example Pay off the card" : "For example Holiday"} /></Field>
    <Field label={debt ? "Which account is the debt in?" : "In which account do you save?"} error={taken && `This account already has the goal "${taken.name}". One account can have one goal.`}>
      <Select bind:value={form.value.accountId} onchange={pickAccount}>
        {#if form.value.accountId === null}<option value={null} disabled>Choose an account</option>{/if}
        {#each accounts as a (a.id)}<option value={a.id}>{a.name}</option>{/each}
      </Select>
    </Field>
    <Field
      label="{debt ? 'What you owed at the start' : 'How much do you need'} ({currency})"
      hint={debt ? "zanto compares it with what you owe today." : "What is in the account already counts."}
      error={form.value.target.trim() && !typed && AMOUNT_HINT}
    >
      <Input bind:value={form.value.target} inputmode="decimal" autocomplete="off" class="text-right tabular-nums" />
    </Field>
    <Field label="Until when? (optional)" hint={late ? "This day has passed, so there is no amount per month." : "Then zanto says how much you need each month."}>
      <Input type="date" bind:value={form.value.date} />
    </Field>
  </div>
</Sheet>
