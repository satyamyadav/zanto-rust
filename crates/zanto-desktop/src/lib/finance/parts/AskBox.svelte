<script lang="ts">
  // The ask box at the bottom of every finance page: the question starts a chat, with the page beside it.
  import AskBox from "$lib/chat/AskBox.svelte";
  import type { Attachment } from "$lib/ipc";
  import { assistant } from "$lib/stores/assistant.svelte";
  import { startChat } from "$lib/stores/chat.svelte";
  import { chats } from "$lib/stores/chats.svelte";
  import { nav, type FinancePage } from "$lib/stores/nav.svelte";
  import { say } from "$lib/stores/toast.svelte";

  const PAGES = ["overview", "transactions", "accounts", "budgets", "import", "categories"];
  const page = $derived(PAGES.includes(nav.page.kind) ? (nav.page as FinancePage) : null);

  /** The page, month and filters. No amounts, also not one that was searched for. */
  function lookingAt(page: FinancePage) {
    const month = "month" in page ? page.month : undefined;
    if (page.kind !== "transactions" || !page.filter) return { page: page.kind, ...(month && { month }) };
    const { min, max, text, ...filter } = page.filter;
    return { page: page.kind, filter: { ...filter, ...(text && !/\d/.test(text) && { text }) } };
  }

  async function send(text: string, attachments: Attachment[], skill?: string) {
    const from = $state.snapshot(page) as FinancePage;
    try {
      const chat = await startChat(text, attachments, lookingAt(from), skill);
      // Only if the user is still where the question was asked.
      if (nav.page.kind === from.kind) {
        nav.openSide(chat.id, from);
        nav.go({ kind: "chat", chatId: chat.id });
      }
      void chats.reload();
      return true;
    } catch (e) {
      say(String(e));
      return false;
    }
  }

  // The line with "Undo" stands above it.
  let height = $state(0);
  $effect(() => {
    const { style } = document.documentElement;
    style.setProperty("--ask-bar", `${height}px`);
    return () => style.removeProperty("--ask-bar");
  });
</script>

{#if assistant.on && page}
  <div bind:offsetHeight={height} role="group" aria-label="Ask the assistant" class="border-t bg-background px-6 py-3">
    <AskBox chatId={null} chat={null} onsend={send} focus={false} />
  </div>
{/if}
