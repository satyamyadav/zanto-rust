<script lang="ts">
  import { onMount, untrack } from "svelte";
  import ErrorState from "$lib/components/ErrorState.svelte";
  import Loaded from "$lib/components/Loaded.svelte";
  import PageBar from "$lib/components/PageBar.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { day } from "$lib/format";
  import { ipc, type Account, type AccountType } from "$lib/ipc";
  import { draft } from "$lib/stores/drafts.svelte";
  import { live } from "$lib/stores/live.svelte";
  import { nav } from "$lib/stores/nav.svelte";
  import CircleCheck from "@lucide/svelte/icons/circle-check";
  import { today } from "./parts/days";
  import Field from "./parts/Field.svelte";
  import FileList from "./parts/FileList.svelte";
  import { files } from "./parts/files.svelte";
  import { AMOUNT_HINT, CURRENCIES, currencyHere, parseAmount } from "./parts/money";
  import Select from "./parts/Select.svelte";
  import ShopTable from "./parts/ShopTable.svelte";
  import { ACCOUNT_TYPES, hasPayments, some } from "./parts/words";

  /** The last step offers the assistant, if it is off. */
  let off = $state(false);
  ipc.getSettings().then((s) => (off = !s.assistant.on), () => {});
  const STEPS = $derived(off ? 5 : 4);
  // Stays while the app runs, also when the user looks at another page.
  const form = draft("first_start", {
    step: 1, currency: currencyHere(), name: "", type: "checking" as AccountType, balance: "",
    /** The user doesn't know the balance. */
    unknown: false,
  });
  const f = $derived(form.value);

  const data = live(async () => {
    const known = untrack(() => files.known);
    const [{ accounts }, { statements }, { shops }, { categories }, { latestMonth, thisMonth }] = await Promise.all([
      ipc.financeQuery("accounts"), ipc.financeQuery("statements"), ipc.financeQuery("rules"), ipc.financeQuery("categories"), ipc.financeQuery("overview", {}),
    ]);
    files.forget(known, statements);
    return { accounts, statements, shops, categories, latestMonth, thisMonth };
  }, "finance");
  const account = $derived<Account | undefined>(data.data?.accounts.find(hasPayments));
  // The account is there already: the first two questions are answered.
  let offered = $state(false);
  const step = $derived(offered ? 5 : f.step < 3 && account ? 3 : f.step);

  onMount(() => {
    const off = ipc.onFileDrop((paths) => files.add(() => ipc.acceptDropped(paths)));
    return () => {
      off.then((stop) => stop());
      files.leave();
    };
  });

  let heading = $state<HTMLElement>();
  let busy = $state(false);
  let error = $state<string | null>(null);
  async function go(to: number, first?: () => Promise<unknown>) {
    if (busy) return;
    busy = true;
    error = null;
    try {
      await first?.();
      form.value.step = to;
      await data.reload();
      heading?.focus();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }
  const submit = (run: () => unknown) => (e: Event) => {
    e.preventDefault();
    run();
  };

  const imported = $derived((data.data?.statements ?? []).filter((s) => s.status !== "held"));
  const span = $derived([imported.map((s) => s.start).sort()[0], imported.map((s) => s.end).sort().at(-1)]);
  const count = $derived(imported.reduce((n, s) => n + s.rowCount, 0));

  const owed = $derived(account?.type === "credit");
  const typed = $derived(account ? parseAmount(f.balance, account.currency) : null);
  const saveBalance = () =>
    go(4, () => {
      const { id, name, type, currency } = account!;
      return ipc.financeAction("save_account", { id, name, type, currency, balance: { amount: owed ? -typed! : typed!, date: today() } });
    });
  function finish() {
    if (off && !offered) {
      offered = true;
      return;
    }
    overview();
  }
  function overview() {
    const { latestMonth, thisMonth } = data.data!;
    nav.replace({ kind: "overview", ...(latestMonth && latestMonth !== thisMonth && { month: latestMonth }) });
  }
</script>

{#snippet title(text: string)}
  <h2 bind:this={heading} tabindex="-1" class="text-base font-semibold outline-none">{text}</h2>
{/snippet}

<div class="mx-auto max-w-2xl">
  <PageHeader title="Welcome to zanto">
    {#snippet action()}<Button variant="ghost" onclick={() => nav.replace({ kind: "overview" })}>Skip</Button>{/snippet}
    <p class="text-muted-foreground">See where your money goes, from your own bank and card statements. Everything stays on this Mac.</p>
    <div class="flex items-center gap-3 text-xs text-muted-foreground">
      <span>Step {step} of {STEPS}</span>
      <div class="flex flex-1 gap-1.5" aria-hidden="true">
        {#each { length: STEPS } as _, i (i)}<span class="h-1 flex-1 rounded-full {i < step ? 'bg-primary' : 'bg-muted'}"></span>{/each}
      </div>
    </div>
  </PageHeader>

  <Loaded from={data}>
    {#snippet children({ statements, shops, categories, accounts })}
      <div class="space-y-6">
        {#if error}<ErrorState text={error} line onretry={() => (error = null)} />{/if}

        {#if step === 1}
          <form class="space-y-5 rounded-xl border bg-card p-6" onsubmit={submit(() => go(2, () => ipc.financeAction("save_money_settings", { currency: f.currency })))}>
            {@render title("Which currency do you use most?")}
            <Field label="Currency" hint="You can add accounts in other currencies later.">
              <Select bind:value={form.value.currency}>
                {#if !f.currency}<option value="" disabled>Choose a currency</option>{/if}
                {#each CURRENCIES as c (c.code)}<option value={c.code}>{c.code} · {c.name}</option>{/each}
              </Select>
            </Field>
            <Button type="submit" disabled={!f.currency || busy}>Continue</Button>
          </form>
        {:else if step === 2}
          <form class="space-y-5 rounded-xl border bg-card p-6" onsubmit={submit(() => f.name.trim() && go(3, () => ipc.financeAction("save_account", { name: f.name.trim(), type: f.type, currency: f.currency })))}>
            {@render title("Your first account")}
            <Field label="Name"><Input bind:value={form.value.name} autocomplete="off" placeholder="My bank" /></Field>
            <Field label="Kind">
              <Select bind:value={form.value.type}>
                {#each Object.entries(ACCOUNT_TYPES) as [value, label] (value)}{#if value !== "investment"}<option {value}>{label}</option>{/if}{/each}
              </Select>
            </Field>
            <div class="flex gap-2">
              <Button type="submit" disabled={!f.name.trim() || busy}>Continue</Button>
              <Button variant="ghost" onclick={() => go(1)}>Back</Button>
            </div>
          </form>
        {:else if step === 3}
          {@render title(`The statements of ${account?.name ?? "your account"}`)}
          <FileList accounts={accounts.filter((a) => !a.closed && hasPayments(a))} {statements} onimported={(done) => { if (done.some((d) => d.status !== "held")) go(4); }}>
            {#snippet other()}<Button variant="ghost" onclick={() => go(4)}>{imported.length ? "Continue" : "I'll type payments myself"}</Button>{/snippet}
          </FileList>
        {:else if step === 5}
          <div class="space-y-4 rounded-xl border bg-card p-6">
            {@render title("Turn on the assistant")}
            <p>Optional. It answers questions about your money. It can run on this Mac, or online. You can do this later too.</p>
            <div class="flex gap-2">
              <Button onclick={() => nav.replace({ kind: "setup" })}>Turn on the assistant</Button>
              <Button variant="ghost" onclick={overview}>Not now</Button>
            </div>
          </div>
        {:else}
          <div class="flex items-center gap-3">
            <CircleCheck class="size-6 shrink-0 text-success" />
            {@render title(count ? `${some(count, "payment")} from ${day(span[0]!)} to ${day(span[1]!)}` : `${account?.name ?? "Your account"} is ready`)}
          </div>

          {#if account && account.balanceDate === null && !f.unknown}
            <form class="space-y-4 rounded-xl border bg-card p-6" onsubmit={submit(() => typed !== null && saveBalance())}>
              <div class="max-w-xs">
                <Field label={owed ? `How much do you owe today? (${account.currency})` : `How much is in it today? (${account.currency})`} hint="Use the booked balance, without pending payments." error={f.balance.trim() && typed === null && AMOUNT_HINT}>
                  <Input bind:value={form.value.balance} inputmode="decimal" autocomplete="off" class="text-right tabular-nums" />
                </Field>
              </div>
              <div class="flex gap-2">
                <Button type="submit" variant="outline" disabled={typed === null || busy}>Save</Button>
                <Button variant="ghost" onclick={() => (form.value.unknown = true)}>I don't know</Button>
              </div>
            </form>
          {/if}

          {#if shops.length}
            <section aria-label="Sort your payments" class="space-y-3">
              <h3 class="text-base font-semibold">Sort your payments: {some(shops.length, "shop")}</h3>
              <p class="text-muted-foreground">Choose a category for the largest ones. zanto remembers it for the next statement. You can go on at any time.</p>
              <ShopTable {shops} {categories} code={false} />
            </section>
          {:else if !count}
            <p>You can now add your payments one by one, or import a statement later.</p>
          {/if}
          <PageBar>
            <span class="flex-1"></span>
            {#if !count}<Button size="lg" variant="outline" onclick={() => nav.replace({ kind: "transactions" })}>Add a payment</Button>{/if}
            <Button size="lg" class="px-4" onclick={finish}>See your overview</Button>
          </PageBar>
        {/if}
      </div>
    {/snippet}
  </Loaded>
</div>
