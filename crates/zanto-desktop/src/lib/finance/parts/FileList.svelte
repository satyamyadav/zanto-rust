<script lang="ts">
  import { tick, type Snippet } from "svelte";
  import { Button } from "$lib/components/ui/button";
  import PageBar from "$lib/components/PageBar.svelte";
  import { ipc, type Account, type Imported, type StatementInfo } from "$lib/ipc";
  import Upload from "@lucide/svelte/icons/upload";
  import AccountSheet from "./AccountSheet.svelte";
  import FileCard from "./FileCard.svelte";
  import { doesntAddUp, files, needsAnswer } from "./files.svelte";
  import { steady } from "./steady";
  import { some } from "./words";

  /** The place for files, the files, and "Import". */
  let { accounts, statements, next, other, onimported }: {
    /** Open ones. */
    accounts: Account[];
    statements: StatementInfo[];
    /** What to do after an import. */
    next?: { text: string; go: () => void };
    /** Another way on. */
    other?: Snippet;
    onimported?: (done: Imported[]) => void;
  } = $props();

  const target = $derived(accounts.find((a) => a.id === files.account));
  const ready = $derived(files.ready.length);
  /** "ready" isn't the word for a file whose balance doesn't add up. */
  const readyText = $derived.by(() => {
    const wrong = files.ready.filter(doesntAddUp).length;
    if (!wrong) return `${some(ready, "file")} ready`;
    const which = wrong < ready ? `${wrong} ${wrong === 1 ? "doesn't" : "don't"} add up` : ready === 1 ? "its balance doesn't add up" : "their balances don't add up";
    return `${some(ready, "file")} to import, ${which}`;
  });
  const asked = $derived(files.items.filter(needsAnswer));
  const over = $derived(!ready && !files.reading && !asked.length ? files.last : null);

  let list = $state<HTMLElement>();
  let result = $state<HTMLElement>();
  /** To the first file that waits for an answer. */
  function answer() {
    const card = list?.querySelectorAll<HTMLElement>(":scope > section")[files.items.indexOf(asked[0])];
    card?.scrollIntoView({ block: "start" });
    card?.querySelector<HTMLElement>("select, input")?.focus({ preventScroll: true });
  }
  // `onimported?.(await …)` would import nothing without a listener.
  async function run() {
    const done = await files.importAll();
    // The button is gone.
    await tick();
    if (document.activeElement === document.body) result?.focus();
    onimported?.(done);
  }

  /** The file that waits for a new account. */
  let forNew = $state.raw<{ path: string } | null>(null);
  function added(id: number) {
    const item = files.items.find((i) => i.path === forNew?.path);
    if (!item) return;
    item.accountId = id;
    files.read(item);
  }
</script>

<div use:steady bind:this={list} class="space-y-4">
  <div class={["rounded-xl border-2 border-dashed bg-card", files.items.length ? "flex flex-wrap items-center gap-x-4 gap-y-2 px-4 py-2.5" : "flex flex-col items-center gap-3 px-6 py-8 text-center"]}>
    {#if !files.items.length}<div class="rounded-full bg-accent p-3 text-accent-foreground"><Upload class="size-5" /></div>{/if}
    <p class={files.items.length ? "min-w-40 flex-1" : "max-w-md"}>
      {target ? `Drop the statements of ${target.name} here.` : files.items.length ? "Drop more files here." : "Download a statement from your bank's website as PDF, CSV or Excel and drop it here."}
    </p>
    <Button variant={files.items.length ? "outline" : "default"} onclick={() => files.add(ipc.pickFiles)}>Choose files</Button>
    {#if !files.items.length}<p class="text-xs text-muted-foreground">Your files are read on this Mac. Nothing is uploaded.</p>{/if}
  </div>

  {#each files.items as item (item.path)}
    <!-- The card writes into the item, which stays in the list. -->
    <FileCard bind:item={() => item, () => {}} {accounts} statement={statements.find((s) => s.id === item.imported?.statementId)} onaccount={() => (forNew = { path: item.path })} />
  {/each}

  {#if ready || files.reading || asked.length || (over && next) || other}
    <PageBar>
      {@render other?.()}
      <p bind:this={result} tabindex="-1" class="flex min-w-40 flex-1 flex-wrap items-center gap-x-1.5 outline-none">
        {#if files.importing}
          Importing…
        {:else if files.reading}
          Reading {some(files.reading, "file")}…
        {:else if over}
          {over.added ? `${some(over.added, "payment")} added.` : over.held ? "Nothing is counted yet." : "No new payments."}
        {:else}
          {#if ready}<span>{readyText}{asked.length ? "," : "."}</span>{/if}
          {#if asked.length}<Button variant="link" class="h-auto px-0" onclick={answer}>{ready ? asked.length : some(asked.length, "file")} {asked.length === 1 ? "needs" : "need"} an answer</Button>{/if}
        {/if}
      </p>
      {#if ready || files.importing}
        <Button size="lg" class="px-6" disabled={files.importing || files.reading > 0} onclick={run}>
          {files.importing ? "Importing…" : ready === 1 ? "Import" : `Import ${some(ready, "file")}`}
        </Button>
      {:else if over && next}
        <Button size="lg" class="px-6" onclick={next.go}>{next.text}</Button>
      {/if}
    </PageBar>
  {/if}
</div>

{#key forNew}
  {#if forNew}<AccountSheet onsaved={added} />{/if}
{/key}
