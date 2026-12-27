<script lang="ts">
  import { onMount, untrack } from "svelte";
  import Loaded from "$lib/components/Loaded.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import { Button } from "$lib/components/ui/button";
  import { day } from "$lib/format";
  import { ipc, type StatementInfo } from "$lib/ipc";
  import { confirm } from "$lib/stores/confirm.svelte";
  import { live } from "$lib/stores/live.svelte";
  import { nav, type Page } from "$lib/stores/nav.svelte";
  import { say } from "$lib/stores/toast.svelte";
  import { tryAct } from "./parts/act";
  import BalanceQuestion from "./parts/BalanceQuestion.svelte";
  import Block from "./parts/Block.svelte";
  import FileList from "./parts/FileList.svelte";
  import { files } from "./parts/files.svelte";
  import Line from "./parts/Line.svelte";
  import More from "./parts/More.svelte";
  import PageMenu from "./parts/PageMenu.svelte";
  import Pairs from "./parts/Pairs.svelte";
  import Quality from "./parts/Quality.svelte";
  import Rows from "./parts/Rows.svelte";
  import Statement from "./parts/Statement.svelte";
  import { steady } from "./parts/steady";
  import { some, statementState } from "./parts/words";

  let { page }: { page: Extract<Page, { kind: "import" }> } = $props();

  const data = live(async () => {
    const known = untrack(() => files.known);
    const [{ statements }, { accounts }, { matches, quality }, { shops }] = await Promise.all([
      ipc.financeQuery("statements"), ipc.financeQuery("accounts"), ipc.financeQuery("reviews"), ipc.financeQuery("rules"),
    ]);
    files.forget(known, statements);
    return { statements, accounts, matches, quality, shops: shops.length };
  }, "finance");

  // Dropped files are taken from the first moment on, and also while one statement is open.
  onMount(() => {
    const off = ipc.onFileDrop((paths) => files.add(() => ipc.acceptDropped(paths)));
    return () => {
      off.then((stop) => stop());
      files.leave();
    };
  });

  const PART = 20;
  let shown = $state(PART);
  const open = (statementId: number) => nav.go({ kind: "import", statementId });

  async function remove(s: StatementInfo) {
    try {
      const { removal } = await ipc.financeQuery("statement", { id: s.id });
      const { removed, edited, stay } = removal!;
      const yes = await confirm({
        title: `Remove ${s.file}?`,
        body: [
          `${some(removed, "payment")} will go.`,
          edited && `${edited} of them ${edited === 1 ? "was" : "were"} changed by you.`,
          stay && `${stay} ${stay === 1 ? "is" : "are"} also in another statement or typed by you, and ${stay === 1 ? "stays" : "stay"}.`,
          "You can import the file again, also into another account.",
        ].filter(Boolean).join(" "),
        action: `Remove ${some(removed, "payment")}`,
        destructive: true,
      });
      if (yes) await tryAct("remove_statement", { id: s.id }, `Removed ${s.file}`);
    } catch (e) {
      say(String(e));
    }
  }
</script>

{#if page.statementId !== undefined}
  {#key page.statementId}<Statement id={page.statementId} onremove={remove} />{/key}
{:else}
  <PageHeader title="Import">
    {#snippet action()}<PageMenu />{/snippet}
  </PageHeader>

  <div class="space-y-6">
    <FileList accounts={(data.data?.accounts ?? []).filter((a) => !a.closed)} statements={data.data?.statements ?? []} />

    <Loaded from={data}>
      {#snippet loading()}<Rows />{/snippet}
      {#snippet children({ statements, accounts, matches, quality, shops })}
        {@const held = statements.filter((s) => s.status === "held")}
        {@const asked = accounts.filter((a) => a.question)}
        {@const code = new Set(accounts.map((a) => a.currency)).size > 1}
        {@const done = statements.filter((s) => s.status !== "held")}
        <div class="space-y-6">
          {#if held.length || matches.length || asked.length}
            <Block title="Needs you">
              <div use:steady class="space-y-3">
                {#each held as s (s.id)}
                  <Line warn>
                    {s.file}, {s.account}: the balance doesn't add up, so its {some(s.rowCount, "payment")} {s.rowCount === 1 ? "isn't" : "aren't"} counted.
                    {#snippet actions()}<Button variant="outline" size="sm" aria-label="Check {s.file}" onclick={() => open(s.id)}>Check it</Button>{/snippet}
                  </Line>
                {/each}
                {#each asked as a (a.id)}<BalanceQuestion account={a} name {code} />{/each}
                {#if matches.length}
                  <p class="pt-1 text-muted-foreground">{matches.length === 1 ? "These two payments may belong together. Both count" : `${matches.length} pairs of payments may belong together. Both sides count`} until you decide.</p>
                  <Pairs {matches} {code} />
                {/if}
              </div>
            </Block>
          {/if}

          {#if done.length}
            {#if shops}
              <div class="flex flex-wrap items-center gap-3 rounded-xl border bg-card px-4 py-3">
                <span class="min-w-40 flex-1">{some(shops, "shop")} without a category. Sort them once, and zanto remembers.</span>
                <Button variant="outline" onclick={() => nav.go({ kind: "categories", section: "shops" })}>Sort by shop</Button>
              </div>
            {/if}
            <Block title="Imported">
              <ul use:steady class="-my-2 divide-y">
                {#each done.slice(0, shown) as s (s.id)}
                  <li class="flex flex-wrap items-center gap-x-3 gap-y-1.5 py-2.5">
                    <div class="min-w-0 flex-1 basis-full @lg:basis-0">
                      <div class="truncate font-medium" title={s.file}>{s.file}</div>
                      <div class="text-xs break-words text-muted-foreground">
                        {s.account} · {day(s.start)} to {day(s.end)} · {some(s.rowCount, "payment")}<span class="@lg:hidden">{" · "}{statementState(s)}</span>
                      </div>
                    </div>
                    <span class={["hidden shrink-0 text-xs @lg:block", s.status === "verified" || s.checked ? "text-success-soft-foreground" : "font-medium text-warning-soft-foreground"]}>{statementState(s)}</span>
                    <Button variant="outline" size="sm" aria-label="View payments of {s.file}" onclick={() => nav.go({ kind: "transactions", filter: { statementId: s.id } })}>View payments</Button>
                    <More
                      small
                      label="More for {s.file}"
                      items={[
                        { label: "Look at the statement", onselect: () => open(s.id) },
                        ...(s.status !== "verified" && !s.checked
                          ? [{ label: "I checked these payments", onselect: () => tryAct("mark_checked", { id: s.id }, `${s.file} is marked as checked by you`) }]
                          : []),
                        { label: "Remove statement…", destructive: true, onselect: () => remove(s) },
                      ]}
                    />
                  </li>
                {/each}
              </ul>
              {#if done.length > shown}<Button variant="ghost" class="mt-2" onclick={() => (shown += PART)}>Show more ({done.length - shown})</Button>{/if}
              <p class="mt-4 text-xs text-muted-foreground">A checked balance finds missing payments and wrong amounts. It can't find a wrong date or name.</p>
            </Block>
            <Quality quality={{ ...quality, heldStatements: 0, matchesWaiting: 0, uncheckedStatements: 0 }} />
          {:else if !held.length && !files.items.length}
            <p class="py-6 text-center text-muted-foreground">Your statements will be listed here. You can look at each one, and take it out again.</p>
          {/if}
        </div>
      {/snippet}
    </Loaded>
  </div>
{/if}
