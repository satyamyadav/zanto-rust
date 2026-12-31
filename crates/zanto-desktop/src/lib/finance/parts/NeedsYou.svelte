<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import type { Account, Match, StatementInfo } from "$lib/ipc";
  import { usePlace, type Page } from "$lib/stores/nav.svelte";
  import { tryAct } from "./act";
  import BalanceQuestion from "./BalanceQuestion.svelte";
  import Line from "./Line.svelte";
  import Pairs from "./Pairs.svelte";
  import { steady } from "./steady";
  import { some } from "./words";

  const nav = usePlace();
  /** What only the user can decide. All groups are named at the top and one is open, so nothing waits hidden further down. */
  let { group, held, asked, matches, open: compare, code, deposits, done }: {
    group?: Extract<Page, { kind: "import" }>["group"];
    held: StatementInfo[];
    /** Accounts whose balance is in question. */
    asked: Account[];
    matches: Match[];
    /** Nobody has compared them yet. */
    open: StatementInfo[];
    code: boolean;
    /** The names of the deposits and investments. */
    deposits: string[];
    done: () => void;
  } = $props();

  const groups = $derived(
    ([
      held.some((s) => s.scan)
        ? { id: "statements", name: "To check", count: held.length, title: "Statements to check", text: "Their payments don't count until you have checked them." } as const
        : { id: "statements", name: "Don't add up", count: held.length, title: "Statements that don't add up", text: "Their payments don't count until you have looked at them." } as const,
      { id: "balances", name: "Different balances", count: asked.length, title: "Different balances", text: "Your statement says something else than the balance you typed." },
      { id: "pairs", name: "May belong together", count: matches.length, title: "Payments that may belong together", text: "Until you decide, everything counts." },
      { id: "unchecked", name: "Not checked", count: compare.length, title: "Statements without a checked balance", text: "Compare the payments with your paper or PDF. They count already." },
    ] as const).filter((g) => g.count),
  );
  const open = $derived(groups.find((g) => g.id === group) ?? groups[0]);
  const show = (statementId: number) => nav.go({ kind: "import", statementId, group: open.id });
</script>

{#if groups.length > 1}
  <nav aria-label="What needs you" class="mb-4 flex flex-wrap gap-2">
    {#each groups as g (g.id)}
      <button
        type="button"
        aria-current={open?.id === g.id ? "true" : undefined}
        class={[
          "flex h-8 items-center gap-2 rounded-full border px-3 outline-none focus-visible:ring-2 focus-visible:ring-ring",
          open?.id === g.id ? "border-transparent bg-accent font-medium text-accent-foreground" : "bg-card hover:bg-muted",
        ]}
        onclick={() => nav.replace({ kind: "import", tab: "todo", group: g.id })}
      >
        {g.name}<span class="text-xs tabular-nums">{g.count.toLocaleString()}</span>
      </button>
    {/each}
  </nav>
{/if}
{#if open}
  {#key open.id}
    <section aria-label={open.title} class="rounded-xl border bg-card p-4">
      <h2 class="text-base font-semibold outline-none">{open.title}</h2>
      <p class="mb-3 text-muted-foreground">{open.text}</p>
      {#if open.id === "pairs"}
        <Pairs {matches} {code} {deposits} />
      {:else}
        <div use:steady class="space-y-3">
          {#if open.id === "statements"}
            {#each held as s (s.id)}
              <Line warn>
                {s.file}, {s.account}: {some(s.rowCount, "payment")} not counted.
                {#snippet actions()}<Button variant="outline" size="sm" aria-label="Check {s.file}" onclick={() => show(s.id)}>Check it</Button>{/snippet}
              </Line>
            {/each}
          {:else if open.id === "balances"}
            {#each asked as a (a.id)}<BalanceQuestion account={a} name {code} />{/each}
          {:else}
            {#each compare as s (s.id)}
              <Line>
                {s.file}, {s.account}: {some(s.rowCount, "payment")}.
                {#snippet actions()}
                  <Button variant="outline" size="sm" aria-label="Compare {s.file}" onclick={() => show(s.id)}>Compare</Button>
                  <Button variant="ghost" size="sm" aria-label="I checked {s.file}" onclick={() => tryAct("mark_checked", { id: s.id }, `${s.file} is marked as checked by you`)}>I checked it</Button>
                {/snippet}
              </Line>
            {/each}
          {/if}
        </div>
      {/if}
    </section>
  {/key}
{:else}
  <div class="flex flex-col items-center gap-4 py-10 text-center">
    <p class="text-muted-foreground">Nothing needs you.</p>
    <Button variant="outline" onclick={done}>See your overview</Button>
  </div>
{/if}
