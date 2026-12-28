<script lang="ts">
  // A placeholder: package 3a fills it.
  import EmptyState from "$lib/components/EmptyState.svelte";
  import PageBar from "$lib/components/PageBar.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import { assistant } from "$lib/stores/assistant.svelte";
  import { draft } from "$lib/stores/drafts.svelte";
  import type { Page } from "$lib/stores/nav.svelte";
  import MessageCircle from "@lucide/svelte/icons/message-circle";

  let { page }: { page: Extract<Page, { kind: "chat" }> } = $props();

  const title = $derived(page.chatId === null ? "New chat" : (assistant.threads.find((t) => t.id === page.chatId)?.title ?? "Chat"));
  const message = $derived(draft(`composer:${page.chatId ?? "new"}`, { text: "" }));
</script>

<PageHeader {title} />
<EmptyState icon={MessageCircle} text="Chats aren't ready yet. What you type below is kept while zanto is open." />
<PageBar label="Your message">
  <textarea
    data-focus
    rows="2"
    aria-label="Message"
    placeholder="Ask about your money…"
    class="mx-auto block w-full max-w-[760px] resize-none rounded-xl border border-input bg-card px-4 py-3 outline-none placeholder:text-muted-foreground focus-visible:ring-2 focus-visible:ring-ring"
    bind:value={message.value.text}
  ></textarea>
</PageBar>
