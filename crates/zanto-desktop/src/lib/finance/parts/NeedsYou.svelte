<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import type { Account, Match, StatementInfo } from "$lib/ipc";
  import { nav, type Page } from "$lib/stores/nav.svelte";
  import ChevronDown from "@lucide/svelte/icons/chevron-down";
  import { tryAct } from "./act";
  import BalanceQuestion from "./BalanceQuestion.svelte";
  import Line from "./Line.svelte";
  import Pairs from "./Pairs.svelte";
  import { steady } from "./steady";
  import { some } from "./words";

  /** What only the user can decide. One group is open at a time, so nothing waits hidden further down. */
  let { group, held, asked, matches, open: compare, code, done }: {
    group?: Extract<Page, { kind: "import" }>["group"];
    held: StatementInfo[];
    /** Accounts whose balance is in question. */
    asked: Account[];
    matches: Match[];
    /** Nobody has compared them yet. */
    open: StatementInfo[];
    code: boolean;
    done: () => void;
  } = $props();

  const groups = $derived(
    ([
      { id: "statements", count: held.length, title: "Statements that don't add up", text: "Their payments don't count until you have looked at them." },
      { id: "balances", count: asked.length, title: "Different balances", text: "Your statement says something else than the balance you typed." },
      { id: "pairs", count: matches.length, title: "Payments that may belong together", text: "Both sides count until you decide." },
      { id: "unchecked", count: compare.length, title: "Statements without a checked balance", text: "Compare the payments with your paper or PDF. They count already." },
    ] as const).filter((g) => g.count),
  );
  const open = $derived((groups.find((g) => g.id === group) ?? groups[0])?.id);
  const show = (statementId: number) => nav.go({ kind: "import", statementId });
</script>

{#each groups as g (g.id)}
  <section aria-label={g.title} class="mb-3 rounded-xl border bg-card">
    <h2>
      <button
        type="button"
        aria-expanded={open === g.id}
        class="flex w-full items-center gap-3 rounded-xl p-4 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring"
        onclick={() => nav.replace({ kind: "import", tab: "todo", group: g.id })}
      >
        <span class="min-w-0 flex-1"><span class="block text-base font-semibold">{g.title}</span><span class="block font-sans text-muted-foreground">{g.text}</span></span>
        <span class="rounded-full bg-muted px-2 font-sans text-xs leading-5 font-medium tabular-nums">{g.count.toLocaleString()}</span>
        <ChevronDown class={["size-4 shrink-0 text-muted-foreground", open === g.id && "rotate-180"]} />
      </button>
    </h2>
    {#if open === g.id}
      <div class="px-4 pb-4">
        {#if g.id === "pairs"}
          <Pairs {matches} {code} />
        {:else}
          <div use:steady class="space-y-3">
            {#if g.id === "statements"}
              {#each held as s (s.id)}
                <Line warn>
                  {s.file}, {s.account}: {some(s.rowCount, "payment")} not counted.
                  {#snippet actions()}<Button variant="outline" size="sm" aria-label="Check {s.file}" onclick={() => show(s.id)}>Check it</Button>{/snippet}
                </Line>
              {/each}
            {:else if g.id === "balances"}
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
      </div>
    {/if}
  </section>
{:else}
  <div class="flex flex-col items-center gap-4 py-10 text-center">
    <p class="text-muted-foreground">Nothing needs you.</p>
    <Button variant="outline" onclick={done}>See your overview</Button>
  </div>
{/each}
