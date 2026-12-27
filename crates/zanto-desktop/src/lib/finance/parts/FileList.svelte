<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import { ipc, type Account, type Imported, type StatementInfo } from "$lib/ipc";
  import Upload from "@lucide/svelte/icons/upload";
  import AccountSheet from "./AccountSheet.svelte";
  import FileCard from "./FileCard.svelte";
  import { files } from "./files.svelte";
  import { steady } from "./steady";
  import { some } from "./words";

  /** The place for files, the files, and "Import". */
  let { accounts, statements, onimported }: {
    /** Open ones. */
    accounts: Account[];
    statements: StatementInfo[];
    onimported?: (done: Imported[]) => void;
  } = $props();

  const target = $derived(accounts.find((a) => a.id === files.account));
  const ready = $derived(files.ready.length);
  // `onimported?.(await …)` would import nothing without a listener.
  async function run() {
    const done = await files.importAll();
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

<div use:steady class="space-y-4">
  <div class="flex flex-col items-center gap-3 rounded-xl border-2 border-dashed bg-card px-6 py-8 text-center">
    <div class="rounded-full bg-accent p-3 text-accent-foreground"><Upload class="size-5" /></div>
    <p class="max-w-md">
      {target ? `Drop the statements of ${target.name} here.` : "Download a statement from your bank's website as PDF, CSV or Excel and drop it here."}
    </p>
    <Button variant={ready ? "outline" : "default"} onclick={() => files.add(ipc.pickFiles)}>Choose files</Button>
    <p class="text-xs text-muted-foreground">Your files are read on this Mac. Nothing is uploaded.</p>
  </div>

  {#each files.items as item (item.path)}
    <!-- The card writes into the item, which stays in the list. -->
    <FileCard bind:item={() => item, () => {}} {accounts} statement={statements.find((s) => s.id === item.imported?.statementId)} onaccount={() => (forNew = { path: item.path })} />
  {/each}

  {#if ready || files.importing}
    <div class="flex justify-end">
      <Button size="lg" class="px-6" disabled={files.importing || files.items.some((i) => i.busy)} onclick={run}>
        {files.importing ? "Importing…" : ready === 1 ? "Import" : `Import ${some(ready, "file")}`}
      </Button>
    </div>
  {/if}
</div>

{#key forNew}
  {#if forNew}<AccountSheet onsaved={added} />{/if}
{/key}
