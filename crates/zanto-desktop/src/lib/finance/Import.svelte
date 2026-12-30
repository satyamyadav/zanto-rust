<script lang="ts">
  import { onMount, untrack } from "svelte";
  import Loaded from "$lib/components/Loaded.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import Tabs from "$lib/components/Tabs.svelte";
  import { Button } from "$lib/components/ui/button";
  import { day } from "$lib/format";
  import { ipc, type StatementInfo } from "$lib/ipc";
  import { confirm } from "$lib/stores/confirm.svelte";
  import { live } from "$lib/stores/live.svelte";
  import { usePlace, type Page } from "$lib/stores/nav.svelte";
  import { say } from "$lib/stores/toast.svelte";
  import { tryAct } from "./parts/act";
  import Attention from "./parts/Attention.svelte";
  import FileList from "./parts/FileList.svelte";
  import { files } from "./parts/files.svelte";
  import { today } from "./parts/days";
  import More from "./parts/More.svelte";
  import PageMenu from "./parts/PageMenu.svelte";
  import NeedsYou from "./parts/NeedsYou.svelte";
  import Rows from "./parts/Rows.svelte";
  import Statement from "./parts/Statement.svelte";
  import { steady } from "./parts/steady";
  import { gapTodos } from "./parts/todos";
  import { hasPayments, some, statementState, unchecked } from "./parts/words";

  const nav = usePlace();
  let { page }: { page: Extract<Page, { kind: "import" }> } = $props();

  const data = live(async () => {
    const known = untrack(() => files.known);
    const [{ statements }, { accounts }, { matches, quality }] = await Promise.all([
      ipc.financeQuery("statements"), ipc.financeQuery("accounts"), ipc.financeQuery("reviews"),
    ]);
    files.forget(known, statements);
    return {
      statements,
      accounts,
      matches,
      gaps: quality.gaps,
      held: statements.filter((s) => s.status === "held"),
      done: statements.filter((s) => s.status !== "held"),
      asked: accounts.filter((a) => a.question),
      open: statements.filter(unchecked),
      code: new Set(accounts.map((a) => a.currency)).size > 1,
      deposits: accounts.filter((a) => !hasPayments(a)).map((a) => a.name),
    };
  }, "finance");
  const d = $derived(data.data);

  // ── Tabs ──
  const tab = $derived(page.tab ?? "files");
  // The account the user came for ends with "Add files": later files could be from any other.
  $effect(() => {
    if (tab !== "files" || page.statementId !== undefined) files.account = null;
  });
  const tabs = $derived([
    { id: "files" as const, name: "Add files" },
    { id: "todo" as const, name: "Needs you", count: d && d.held.length + d.asked.length + d.matches.length + d.open.length },
    { id: "imported" as const, name: "Imported", count: d?.done.length },
  ]);

  /** The month of the latest statement. */
  function overview() {
    const month = d?.done.map((s) => s.end.slice(0, 7)).sort().at(-1);
    nav.go({ kind: "overview", ...(month && month < today().slice(0, 7) && { month }) });
  }
  /** After an import. */
  const next = $derived.by(() => {
    if (d?.held.length) return { text: `Check ${some(d.held.length, "statement")}`, go: () => (d.held.length === 1 ? open(d.held[0].id) : nav.replace({ kind: "import", tab: "todo", group: "statements" })) };
    if (d?.matches.length) return { text: `Decide ${some(d.matches.length, "question")}`, go: () => nav.replace({ kind: "import", tab: "todo", group: "pairs" }) };
    return { text: "See your overview", go: overview };
  });

  // Dropped files are taken from the first moment on, and also while one statement is open.
  onMount(() => {
    const off = ipc.onFileDrop((paths) => {
      if (page.tab) nav.replace({ kind: "import" });
      files.add(() => ipc.acceptDropped(paths));
    });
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
  {#key page.statementId}<Statement id={page.statementId} group={page.group} back={page.back} onremove={remove} />{/key}
{:else}
  <PageHeader title="Import">
    {#snippet action()}<PageMenu />{/snippet}
    {#snippet stay()}
      <Tabs label="Import" {tabs} open={tab} onpick={(id) => nav.replace({ kind: "import", ...(id !== "files" && { tab: id }) })} />
    {/snippet}
  </PageHeader>

  {#if tab === "files"}
    <FileList accounts={(d?.accounts ?? []).filter((a) => !a.closed && hasPayments(a))} statements={d?.statements ?? []} {next} />
  {/if}
  <Loaded from={data}>
    {#snippet loading()}{#if tab !== "files"}<Rows />{/if}{/snippet}
    {#snippet children({ held, asked, matches, open: compare, done, gaps, code, deposits })}
      {#if tab === "todo"}
        <NeedsYou group={page.group} {held} {asked} {matches} open={compare} {code} {deposits} done={overview} />
      {:else if tab === "imported"}
        <div class="space-y-4">
          <Attention label="Missing statements" text={(n) => `${n} statements may be missing.`} todos={gapTodos(nav, gaps)} />
          {#if done.length}
            <ul use:steady aria-label="Imported statements" class="divide-y rounded-xl border bg-card px-4">
              {#each done.slice(0, shown) as s (s.id)}
                <li class="flex flex-wrap items-center gap-x-3 gap-y-1.5 py-2.5">
                  <div class="min-w-0 flex-1 basis-full @lg:basis-0">
                    <div class="truncate font-medium" title={s.file}>{s.file}</div>
                    <div class="text-xs break-words text-muted-foreground">
                      {s.account} · {day(s.start)} to {day(s.end)} · {some(s.rowCount, "payment")}<span class="@lg:hidden">{" · "}{statementState(s)}</span>
                    </div>
                  </div>
                  <span class={["hidden shrink-0 text-xs @lg:block", unchecked(s) ? "font-medium text-warning-soft-foreground" : "text-success-soft-foreground"]}>{statementState(s)}</span>
                  <Button variant="outline" size="sm" aria-label="View payments of {s.file}" onclick={() => nav.go({ kind: "transactions", filter: { statementId: s.id } })}>View payments</Button>
                  <More
                    small
                    label="More for {s.file}"
                    items={[
                      { label: "Look at the statement", onselect: () => open(s.id) },
                      { label: "Remove statement…", destructive: true, onselect: () => remove(s) },
                    ]}
                  />
                </li>
              {/each}
            </ul>
            {#if done.length > shown}<Button variant="ghost" onclick={() => (shown += PART)}>Show more ({done.length - shown})</Button>{/if}
            <p class="text-xs text-muted-foreground">A checked balance finds missing payments and wrong amounts. It can't find a wrong date or name.</p>
          {:else}
            <p class="py-6 text-center text-muted-foreground">Your statements will be listed here. You can look at each one, and take it out again.</p>
          {/if}
        </div>
      {/if}
    {/snippet}
  </Loaded>
{/if}
