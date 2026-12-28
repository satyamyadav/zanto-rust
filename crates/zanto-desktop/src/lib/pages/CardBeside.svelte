<script lang="ts">
  import PageHeader from "$lib/components/PageHeader.svelte";
  import Card from "$lib/cards/Card.svelte";
  import Markdown from "$lib/chat/Markdown.svelte";
  import { chatOf } from "$lib/stores/chat.svelte";
  import type { CardPage } from "$lib/stores/nav.svelte";

  let { page }: { page: CardPage } = $props();
  const chat = $derived(chatOf(page.chatId));
  // As in the answer: after finance data was seen, its text loads nothing from outside.
  const from = $derived(chat.info?.sawFinance ? null : chat.id);
</script>

{#snippet markdown(text: string)}<Markdown {text} {from} />{/snippet}

<PageHeader title={page.block.title} />
<Card block={page.block} chatId={page.chatId} {markdown} />
