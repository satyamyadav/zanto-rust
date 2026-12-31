<script lang="ts">
  import type { Snippet } from "svelte";
  import { Button } from "$lib/components/ui/button";
  import { undo } from "$lib/finance/parts/act";
  import { day } from "$lib/format";
  import { ipc, type Block, type LibraryKind } from "$lib/ipc";
  import { say } from "$lib/stores/toast.svelte";
  import { copyText, fits, shown } from "./shape";
  import Body from "./Body.svelte";

  let { block, chatId = null, onopen, markdown }: {
    /** Without data: it is still being drawn. */
    block: Block;
    /** The chat it is in, for "Save to Library". */
    chatId?: string | null;
    /** "Open": beside the chat. */
    onopen?: (block: Block) => void;
    markdown?: Snippet<[string]>;
  } = $props();

  const card = $derived(shown(block.kind, block.data));
  const ok = $derived(fits(card));
  let asTable = $state(false);
  let details = $state(false);
  let saved = $state(false);
  let undone = $state(false);

  async function takeBack(id: number) {
    try {
      if (await undo([id])) {
        undone = true;
        say("Undone");
      }
    } catch (e) {
      say(String(e));
    }
  }

  async function save() {
    const app = block.origin === "app";
    const table = card.kind === "month_summary" || card.kind === "transactions";
    try {
      const item = await ipc.saveLibrary({
        title: block.title,
        kind: (table ? "table" : card.kind) as LibraryKind,
        content: block.data,
        chatId,
        origin: block.origin,
        asOf: block.asOf ?? null,
      });
      saved = true;
      say(`Saved to Library: ${item.title}`, async () => {
        await ipc.deleteLibrary(item.id);
        saved = false;
      });
    } catch (e) {
      say(String(e));
    }
  }
  async function copy() {
    try {
      await navigator.clipboard.writeText(copyText(card));
      say("Copied");
    } catch {
      say("This couldn't be copied.");
    }
  }
</script>

{#if ok && block.kind === "change"}
  <!-- A change in Finance: one line, with "Undo". -->
  <div class="flex items-center gap-3 rounded-lg border bg-card px-4 py-2">
    <span class={["flex-1 break-words", undone && "text-muted-foreground line-through"]}>{block.data.text}</span>
    {#if undone}<span class="text-muted-foreground">Undone</span>
    {:else}<Button variant="outline" size="sm" onclick={() => block.kind === "change" && takeBack(block.data.operationId)}>Undo</Button>{/if}
  </div>
{:else}
<figure class="@container min-w-0 rounded-xl border bg-card p-4" aria-label={block.title}>
  <figcaption class="mb-3">
    <div class="font-semibold break-words">{block.title}</div>
    <div class="text-xs text-muted-foreground">
      {block.origin === "app" ? (block.asOf ? `From your data on ${day(block.asOf)}` : "From your data") : "Made by the assistant"}
    </div>
  </figcaption>
  {#if block.data === undefined || block.data === null}
    <div class="h-24 animate-pulse rounded-lg bg-muted motion-reduce:animate-none" role="status" aria-label="Drawing {block.title}"></div>
  {:else if !ok}
    <p>This card can't be shown.</p>
    <Button variant="link" size="sm" class="px-0" aria-expanded={details} onclick={() => (details = !details)}>Show details</Button>
    {#if details}<pre class="max-h-64 overflow-auto text-xs">{JSON.stringify(block, null, 2)}</pre>{/if}
  {:else}
    <svelte:boundary>
      <Body {card} title={block.title} {asTable} {markdown} />
      {#snippet failed()}<p>This card can't be shown.</p>{/snippet}
    </svelte:boundary>
    <div class="mt-3 flex flex-wrap gap-1">
      {#if card.kind !== "change" && card.kind !== "json"}
        <Button variant="ghost" size="sm" aria-label="Save {block.title} to Library" disabled={saved} onclick={save}>{saved ? "Saved" : "Save to Library"}</Button>
      {/if}
      <Button variant="ghost" size="sm" aria-label="Copy {block.title}" onclick={copy}>Copy</Button>
      {#if onopen}<Button variant="ghost" size="sm" aria-label="Open {block.title} beside the chat" onclick={() => onopen(block)}>Open</Button>{/if}
      {#if card.kind === "chart"}
        <Button variant="ghost" size="sm" aria-pressed={asTable} onclick={() => (asTable = !asTable)}>{asTable ? "Show as chart" : "Show as table"}</Button>
      {/if}
    </div>
  {/if}
</figure>
{/if}
