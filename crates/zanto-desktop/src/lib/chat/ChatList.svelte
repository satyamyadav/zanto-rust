<script lang="ts">
  import { assistant } from "$lib/stores/assistant.svelte";
  import { nav } from "$lib/stores/nav.svelte";
</script>

<!-- Only the list scrolls, not the menu around it. -->
<section aria-labelledby="chats" class="mt-3 mb-2 flex min-h-0 flex-1 flex-col">
  <h2 id="chats" class="px-3 pb-1 font-sans text-xs font-medium text-muted-foreground">Chats</h2>
  {#if assistant.threads.length}
    <ul class="min-h-0 flex-1 space-y-0.5 overflow-y-auto p-0.5">
      {#each assistant.threads as { id, title } (id)}
        {@const open = nav.page.kind === "chat" && nav.page.chatId === id}
        <li>
          <button
            type="button"
            class={[
              "block h-8 w-full truncate rounded-md px-2.5 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring",
              open ? "bg-sidebar-accent font-medium text-sidebar-accent-foreground" : "hover:bg-sidebar-accent/50",
            ]}
            aria-current={open ? "page" : undefined}
            {title}
            onclick={() => nav.go({ kind: "chat", chatId: id })}
          >
            {title}
          </button>
        </li>
      {/each}
    </ul>
  {:else}
    <p class="px-3 text-xs text-muted-foreground">Your chats appear here.</p>
  {/if}
</section>
