<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import type { Chat, Waiting } from "$lib/stores/chat.svelte";
  import Pencil from "@lucide/svelte/icons/pencil";
  import X from "@lucide/svelte/icons/x";

  /** Messages written while an answer runs. */
  let { chat, onedit }: { chat: Chat; onedit: (message: Waiting) => void } = $props();
</script>

{#if chat.queue.length}
  <div role="group" aria-label="Waiting messages" class="max-h-32 w-full overflow-y-auto rounded-lg border bg-card p-2">
    {#if chat.paused}
      <div class="mb-1 flex flex-wrap items-center gap-2 px-1">
        <p class="flex-1">{chat.queue.length === 1 ? "1 message" : `${chat.queue.length} messages`} waiting.</p>
        <Button size="sm" disabled={chat.running} onclick={() => chat.sendWaiting()}>Send now</Button>
        <Button variant="outline" size="sm" onclick={() => (chat.queue = [])}>Remove all</Button>
      </div>
    {/if}
    <ul>
      {#each chat.queue as m, i (m)}
        <li class="flex items-center gap-1">
          <span class="min-w-0 flex-1 truncate px-1 text-muted-foreground">{m.text}{m.attachments.length ? ` (${m.attachments.length} files)` : ""}</span>
          <Button variant="ghost" size="icon-sm" aria-label="Edit waiting message" title="Edit" onclick={() => onedit(chat.queue.splice(i, 1)[0])}><Pencil /></Button>
          <Button variant="ghost" size="icon-sm" aria-label="Remove waiting message" title="Remove" onclick={() => chat.queue.splice(i, 1)}><X /></Button>
        </li>
      {/each}
    </ul>
  </div>
{/if}
