<script lang="ts">
  import * as Menu from "$lib/components/ui/dropdown-menu";
  import { ipc, type ChatInfo } from "$lib/ipc";
  import { month } from "$lib/format";
  import { asks, openChat } from "$lib/stores/chat.svelte";
  import { chats, PAGE } from "$lib/stores/chats.svelte";
  import { nav } from "$lib/stores/nav.svelte";
  import { say } from "$lib/stores/toast.svelte";
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import CircleHelp from "@lucide/svelte/icons/circle-question-mark";
  import Ellipsis from "@lucide/svelte/icons/ellipsis";
  import Loader from "@lucide/svelte/icons/loader-circle";

  function group(seconds: number) {
    const date = new Date(seconds * 1000);
    const days = Math.round((new Date().setHours(0, 0, 0, 0) - new Date(date).setHours(0, 0, 0, 0)) / 86_400_000);
    if (days <= 0) return "Today";
    if (days === 1) return "Yesterday";
    if (days < 7) return "Last 7 days";
    return month(`${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}`);
  }
  const groups = $derived.by(() => {
    const list: [string, ChatInfo[]][] = [];
    for (const c of chats.list) {
      const name = group(c.updatedAt);
      if (list.at(-1)?.[0] === name) list.at(-1)![1].push(c);
      else list.push([name, [c]]);
    }
    return list;
  });

  function mark(c: ChatInfo) {
    if (c.state === "needs_you" || asks.list.some((a) => a.chatId === c.id)) return "needs you";
    if (c.state === "running" || c.state === "waiting" || openChat(c.id)?.running) return "answering";
    if (c.state === "failed") return "failed";
    return chats.unseen.has(c.id) ? "new answer" : "";
  }

  let menu = $state<string | null>(null);
  let renaming = $state<{ id: string; title: string } | null>(null);
  async function act(work: () => Promise<unknown>) {
    try {
      await work();
    } catch (e) {
      say(String(e));
    }
    await chats.reload();
  }
  function rename() {
    const now = renaming;
    if (!now?.title.trim()) return;
    renaming = null;
    void act(async () => {
      const info = await ipc.updateChat(now.id, { title: now.title.trim() });
      const chat = openChat(now.id);
      if (chat) chat.info = info;
    });
  }
  // Every choice takes the row, and its menu with it. A menu taken away just after it opened is
  // never quite gone, and closes the next one: the library sets it up with a timer of 1 ms, and the
  // choice waits its turn behind that.
  const choose = (run: () => unknown) => setTimeout(run, 1);
  const leave = (id: string) => {
    if (nav.chatId === id) nav.replace({ kind: "chat", chatId: null });
  };
  const archive = (c: ChatInfo) =>
    act(async () => {
      const info = await ipc.updateChat(c.id, { archived: !c.archived });
      const chat = openChat(c.id);
      if (chat) chat.info = info;
      say(c.archived ? "Back in your chats" : "Archived", async () => {
        await act(() => ipc.updateChat(c.id, { archived: c.archived }));
      });
    });
  async function remove(c: ChatInfo) {
    await act(async () => {
      await ipc.deleteChat(c.id);
      leave(c.id);
      say("Deleted", async () => {
        await act(() => ipc.restoreChat(c.id));
      });
    });
  }
  function scrolled(e: Event) {
    const list = e.currentTarget as HTMLElement;
    if (list.scrollHeight - list.scrollTop - list.clientHeight < 100 && chats.list.length < chats.total && chats.list.length >= chats.limit)
      chats.show({ limit: chats.limit + PAGE });
  }
</script>

<!-- Only the list scrolls, not the menu around it. -->
<section aria-labelledby="chats" class="mt-3 mb-2 flex min-h-0 flex-1 flex-col">
  <h2 id="chats" class="px-3 pb-1 font-sans text-xs font-medium text-muted-foreground">{chats.archived ? "Archived chats" : "Chats"}</h2>
  {#if chats.all >= 10 || chats.search}
    <input
      type="text"
      role="searchbox"
      aria-label="Search chats"
      placeholder="Search"
      class="mx-0.5 mb-1 h-8 rounded-md border border-input bg-background px-2.5 outline-none focus-visible:ring-2 focus-visible:ring-ring"
      value={chats.search}
      oninput={(e) => chats.show({ search: e.currentTarget.value, limit: PAGE })}
    />
  {/if}
  <div class="min-h-0 flex-1 overflow-y-auto p-0.5" onscroll={scrolled}>
    <ul class="space-y-0.5">
      {#each groups as [name, list] (name)}
        <li role="presentation" class="px-2.5 pt-2 text-xs text-muted-foreground" aria-hidden="true">{name}</li>
        {#each list as c (c.id)}
          {@const open = nav.chatId === c.id}
          {@const note = mark(c)}
          <li class={["group flex items-center rounded-md", open ? "bg-sidebar-accent text-sidebar-accent-foreground" : "hover:bg-sidebar-accent/50"]}>
            {#if renaming?.id === c.id}
              <!-- svelte-ignore a11y_autofocus -->
              <input
                autofocus
                aria-label="New title"
                class="h-8 w-full min-w-0 rounded-md border border-input bg-background px-2 text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring"
                bind:value={renaming.title}
                onfocus={(e) => e.currentTarget.select()}
                onblur={() => (renaming = null)}
                onkeydown={(e) => {
                  if (e.key === "Enter" && !e.isComposing) rename();
                  else if (e.key === "Escape") renaming = null;
                }}
              />
            {:else}
              <button
                type="button"
                class={["flex h-8 min-w-0 flex-1 items-center gap-2 rounded-md px-2.5 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring", open && "font-medium"]}
                aria-current={open ? "true" : undefined}
                title={c.title}
                onclick={() => nav.go({ kind: "chat", chatId: c.id })}
                oncontextmenu={(e) => {
                  e.preventDefault();
                  menu = c.id;
                }}
              >
                <span class="truncate">{c.title}</span>
                {#if note}
                  <span class="ml-auto shrink-0" title={note}>
                    {#if note === "answering"}<Loader class="size-3.5 animate-spin" />
                    {:else if note === "needs you"}<CircleHelp class="size-3.5 text-primary" />
                    {:else if note === "failed"}<CircleAlert class="size-3.5 text-destructive" />
                    {:else}<span class="block size-2 rounded-full bg-primary"></span>{/if}
                    <span class="sr-only">{note}</span>
                  </span>
                {/if}
              </button>
              <Menu.Root bind:open={() => menu === c.id, (now) => (menu = now ? c.id : null)}>
                <Menu.Trigger
                  aria-label="Options for {c.title}"
                  class="mr-1 rounded p-1 opacity-0 outline-none group-hover:opacity-100 focus-visible:opacity-100 focus-visible:ring-2 focus-visible:ring-ring data-[state=open]:opacity-100"
                >
                  <Ellipsis class="size-4" />
                </Menu.Trigger>
                <!-- The dialog and the field for the new title take the focus themselves. -->
                <Menu.Content class="w-36" onCloseAutoFocus={(e) => renaming && e.preventDefault()}>
                  <Menu.Item onSelect={() => choose(() => (renaming = { id: c.id, title: c.title }))}>Rename</Menu.Item>
                  <Menu.Item onSelect={() => choose(() => archive(c))}>{c.archived ? "Unarchive" : "Archive"}</Menu.Item>
                  <Menu.Item variant="destructive" onSelect={() => choose(() => remove(c))}>Delete</Menu.Item>
                </Menu.Content>
              </Menu.Root>
            {/if}
          </li>
        {/each}
      {/each}
    </ul>
    {#if !chats.list.length}
      <p class="px-2.5 py-1 text-xs text-muted-foreground">
        {chats.search ? "Nothing found." : chats.archived ? "No archived chats." : "Your chats appear here."}
      </p>
    {/if}
    <button type="button" class="mt-2 rounded-md px-2.5 text-xs text-muted-foreground underline" onclick={() => chats.show({ archived: !chats.archived, limit: PAGE })}>
      {chats.archived ? "Back to chats" : "Archived"}
    </button>
  </div>
</section>
