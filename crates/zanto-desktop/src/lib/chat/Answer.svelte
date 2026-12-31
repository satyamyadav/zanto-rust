<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import { day } from "$lib/format";
  import Card from "$lib/cards/Card.svelte";
  import { ipc, type Block, type Msg, type Notice, type ToolUse } from "$lib/ipc";
  import { copy } from "$lib/links.svelte";
  import { assistant } from "$lib/stores/assistant.svelte";
  import type { Chat } from "$lib/stores/chat.svelte";
  import { nav, type FinancePage } from "$lib/stores/nav.svelte";
  import { say } from "$lib/stores/toast.svelte";
  import ErrorCard from "./ErrorCard.svelte";
  import Markdown from "./Markdown.svelte";
  import WorkSteps from "./WorkSteps.svelte";

  /** One answer: its parts, in order. */
  let { parts, chat, last, onmodel }: { parts: Msg[]; chat: Chat; last: boolean; onmodel: () => void } = $props();

  const end = $derived(parts.at(-1)!);
  const running = $derived(last && chat.running);
  const from = $derived(chat.info?.sawFinance ? null : chat.id);
  /** Only the answer: never steps or thinking. */
  const answer = $derived(parts.map((p) => p.text).filter(Boolean).join("\n\n"));

  const NOTICE: Record<Notice["kind"], string> = {
    summarized: "Older messages were summarized.",
    summary_failed: "Older messages couldn't be summarized.",
    loading_model: "Loading the model…",
    trying_again: "Trying again…",
    waiting_for_another_chat: "Waiting for another chat to finish…",
    remark: "",
  };
  /** The line that stays after a form. The words are those of `ask` in `assistant.rs`. */
  function answered(t: ToolUse): string | null {
    if (t.name !== "ask" || t.ok === undefined) return null;
    const said = t.text.match(/^The user answered: (.*)$/s)?.[1];
    // The answer to a form, as the tool got it: it may have amounts.
    if (said !== undefined && assistant.hideAmounts) return "You answered. Amounts are hidden.";
    if (said !== undefined) return `You answered: ${said.replace(/\b\d{4}-\d\d-\d\d\b/g, (d) => day(d))}`;
    return /^The user skipped|stopped/.test(t.text) ? "You answered: no" : null;
  }

  /** What zanto drew with `report`: its "Open" shows the rows behind it, or isn't there. One
   * without `exactRows` is from before, and its "Open" shows the card. */
  const drawn = (block: Block) =>
    block.origin === "app" && (block.kind === "table" || block.kind === "chart" || block.kind === "metric") && block.data?.report && block.data.exactRows !== undefined ? block.data : null;

  /** The finance page with everything a card of zanto shows. */
  function pageOf(block: Block): FinancePage | null {
    const data = drawn(block);
    if (data?.exactRows && data.filter) return { kind: "transactions", filter: data.filter };
    if (block.kind === "transactions") return { kind: "transactions", filter: block.data.filter };
    if (block.kind === "month_summary") return { kind: "overview", month: block.data.month };
    return null;
  }

  async function save() {
    try {
      const title = chat.info?.title ?? "Answer";
      await ipc.saveLibrary({ title, kind: "text", origin: "assistant", asOf: null, chatId: chat.id, content: answer });
      say("Saved to the Library");
    } catch (e) {
      say(String(e));
    }
  }
</script>

{#snippet markdown(text: string)}<Markdown {text} {from} />{/snippet}

<div class="group max-w-[760px] space-y-3">
  <!-- No key: the saved parts have other ids than the live ones, and drawing them anew loses the reading place. -->
  {#each parts as part}
    {#if part.broken}<p class="text-muted-foreground">This part can't be read any more.</p>{/if}
    {#if part.text}<Markdown text={part.text} {from} live={running} />{/if}
    {#if part.tools.length || part.thinking}<WorkSteps {part} />{/if}
    {#each part.blocks as block}
      {@const page = pageOf(block)}
      <!-- "Open": beside the chat, the finance page with all of it, or the card itself. -->
      <Card {block} chatId={chat.id} {markdown} onopen={drawn(block) && !page ? undefined : () => nav.openBeside(chat.id, page ?? { kind: "card", chatId: chat.id, block })} />
    {/each}
    {#each part.tools as t (t.id)}
      {@const line = answered(t)}
      {#if line}<p class="text-muted-foreground">{line}</p>{/if}
    {/each}
    {#each part.notices as n}<p class="text-xs text-muted-foreground">{n.text ?? NOTICE[n.kind]}</p>{/each}
  {/each}
  {#if !running}
    {#if end.state === "stopped"}<p class="text-xs text-muted-foreground">Stopped.</p>{/if}
    {#if end.error}<ErrorCard error={end.error} {chat} {last} {onmodel} />{/if}
    {#if chat.again && last}
      <div role="group" aria-label="Try again?" class="flex flex-wrap items-center gap-2 rounded-lg bg-warning-soft px-4 py-3">
        <p class="w-full">
          The assistant already made {chat.again.changes === 1 ? "1 change" : `${chat.again.changes} changes`}.
          {chat.again.canUndo ? "Undo and try again?" : "They can't be undone any more."}
        </p>
        <Button size="sm" onclick={() => chat.retry(chat.again!.canUndo ? "undo" : "keep")}>{chat.again.canUndo ? "Undo and try again" : "Try again anyway"}</Button>
        <Button variant="outline" size="sm" onclick={() => (chat.again = null)}>Cancel</Button>
      </div>
    {/if}
    {#if answer || last}
      <div class="flex gap-1 opacity-0 group-focus-within:opacity-100 group-hover:opacity-100" role="group" aria-label="This answer">
        {#if answer}
          <Button variant="ghost" size="sm" onclick={() => copy(answer)}>Copy</Button>
          <Button variant="ghost" size="sm" onclick={save}>Save to Library</Button>
        {/if}
        {#if last && assistant.on}<Button variant="ghost" size="sm" onclick={() => chat.retry()}>Try again</Button>{/if}
      </div>
    {/if}
  {/if}
</div>
