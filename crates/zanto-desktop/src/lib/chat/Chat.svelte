<script lang="ts">
  import { tick, untrack } from "svelte";
  import { Button } from "$lib/components/ui/button";
  import ErrorState from "$lib/components/ErrorState.svelte";
  import Loading from "$lib/components/Loading.svelte";
  import PageBar from "$lib/components/PageBar.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import { month } from "$lib/format";
  import { ipc, type Attachment, type Msg, type NextStep } from "$lib/ipc";
  import { assistant } from "$lib/stores/assistant.svelte";
  import { askFor, chatOf, RUNNING, startChat, toPage, type Chat } from "$lib/stores/chat.svelte";
  import { chats } from "$lib/stores/chats.svelte";
  import { live } from "$lib/stores/live.svelte";
  import { nav, type Page } from "$lib/stores/nav.svelte";
  import { say } from "$lib/stores/toast.svelte";
  import ArrowDown from "@lucide/svelte/icons/arrow-down";
  import Pencil from "@lucide/svelte/icons/pencil";
  import Answer from "./Answer.svelte";
  import Attachments from "./Attachments.svelte";
  import AskBox from "./AskBox.svelte";
  import Question from "./Question.svelte";

  let { page }: { page: Extract<Page, { kind: "chat" }> } = $props();

  let chat = $state.raw<Chat | null>(null);
  /** The title being typed. */
  let renaming = $state<string | null>(null);
  $effect.pre(() => {
    const id = page.chatId;
    untrack(() => {
      chat = id === null ? null : chatOf(id);
      renaming = null;
      if (chat) void chat.load();
    });
  });

  $effect(() => {
    if (chat && nav.shows("chat") && chats.unseen.has(chat.id)) chats.unseen.delete(chat.id);
  });

  const info = $derived(chat && (chats.list.find((c) => c.id === chat!.id) ?? chat.info));
  const title = $derived(page.chatId === null ? "New chat" : (info?.title ?? "Chat"));
  const ask = $derived(page.chatId === null ? undefined : askFor(page.chatId));
  const inline = $derived(ask?.kind === "form" && ask.place === "inline" ? ask : undefined);
  const boxed = $derived(ask && !inline ? ask : undefined);

  /** Your messages, and the answers with all their parts. */
  const turns = $derived.by(() => {
    const list: ({ user: Msg; parts?: never } | { user?: never; parts: Msg[] })[] = [];
    for (const m of chat?.shown ?? []) {
      const before = list.at(-1);
      if (m.role === "user") list.push({ user: m });
      else if (before?.parts && before.parts[0].turnId === m.turnId) before.parts.push(m);
      else list.push({ parts: [m] });
    }
    return list;
  });
  const lastAnswer = $derived(turns.at(-1)?.parts);
  const steps = $derived(chat && !chat.running && !ask && assistant.on ? (lastAnswer?.at(-1)?.nextSteps ?? []).slice(0, 3) : []);

  // ── Waiting for the first word, or for what comes after a step ──
  const coming = $derived(chat?.live.at(-1));
  const waiting = $derived(!!chat?.running && !ask && (coming?.tools.length ? coming.tools.every((t) => t.ok !== RUNNING) : !coming?.text));
  const started = $derived(!!chat?.live.some((m) => m.text || m.tools.length));
  let slow = $state(false);
  $effect(() => {
    slow = false;
    if (!waiting || started || (info?.provider ?? assistant.provider) !== "ollama") return;
    const timer = setTimeout(() => (slow = true), 15_000);
    return () => clearTimeout(timer);
  });

  // ── Reading position: it follows the answer only from the end ──
  let root = $state<HTMLElement>();
  let atEnd = $state(true);
  let opening = false;
  const area = () => root?.closest<HTMLElement>("[data-area]");
  /** Where the view was last: only the user takes it up from there. */
  let top = 0;
  const toEnd = () => {
    const box = area();
    if (!box) return;
    box.scrollTop = box.scrollHeight;
    top = box.scrollTop;
  };
  $effect.pre(() => {
    page.chatId;
    opening = true;
    atEnd = true;
  });
  $effect(() => {
    const box = area();
    if (!box || !root) return;
    box.style.overflowAnchor = "none";
    const grown = new ResizeObserver(() => {
      if (page.chatId === null) return;
      if (atEnd || opening) toEnd();
      if (opening && chat?.loaded) requestAnimationFrame(() => (opening = false));
    });
    grown.observe(root);
    grown.observe(box);
    top = box.scrollTop;
    const scrolled = async () => {
      // Only going up leaves the end: an event can arrive after the answer has grown.
      const up = box.scrollTop < top;
      top = box.scrollTop;
      if (opening) return;
      if (box.scrollHeight - box.scrollTop - box.clientHeight < 40) atEnd = true;
      else if (up) atEnd = false;
      if (box.scrollTop < 200 && chat?.hasMore && !older) {
        older = true;
        const height = box.scrollHeight;
        await chat.older();
        await tick();
        box.scrollTop += box.scrollHeight - height;
        older = false;
      }
    };
    box.addEventListener("scroll", scrolled);
    return () => {
      grown.disconnect();
      box.removeEventListener("scroll", scrolled);
      box.style.overflowAnchor = "";
    };
  });
  let older = false;
  // Also at once: what goes and comes within one frame (next steps, then the new message) moves
  // the view up with no one scrolling, and the late scroll event would leave the end.
  $effect(() => {
    turns;
    steps;
    waiting;
    if (page.chatId !== null && untrack(() => atEnd)) toEnd();
  });

  /** A form in the answer that is out of view. */
  let card = $state<HTMLElement>();
  let cardSeen = $state(true);
  $effect(() => {
    if (!card) return void (cardSeen = true);
    const watch = new IntersectionObserver(([e]) => (cardSeen = e.isIntersecting));
    watch.observe(card);
    return () => watch.disconnect();
  });

  // ── Sending ──
  let askBox = $state<ReturnType<typeof AskBox>>();
  async function send(text: string, attachments: Attachment[] = [], skill?: string) {
    atEnd = true;
    if (chat) return chat.send(text, attachments);
    try {
      const made = await startChat(text, attachments, nav.lookingAt(), skill);
      if (nav.chatId === null) nav.replace({ kind: "chat", chatId: made.id });
      void chats.reload();
      return true;
    } catch (e) {
      say(String(e));
      return false;
    }
  }
  async function next(step: NextStep) {
    if (step.from === "assistant") {
      askBox?.fill(step.text);
    } else if (step.page) {
      const found = await toPage(step.page);
      if (found) nav.openBeside(page.chatId, found);
    } else void send(step.text);
  }

  // ── Header ──
  async function rename() {
    const title = renaming?.trim();
    if (!title || !chat) return;
    try {
      chat.info = await ipc.updateChat(chat.id, { title });
      renaming = null;
      void chats.reload();
    } catch (e) {
      say(String(e));
    }
  }

  // ── A new chat ──
  const overview = live(async () => (page.chatId === null && assistant.on ? ipc.financeQuery("overview", {}) : null), "finance");
  const suggestions = $derived.by(() => {
    const o = overview.data;
    const list: string[] = [];
    if (!o) return list;
    if (o.uncategorized) list.push(`Sort my ${o.uncategorized} uncategorized payment${o.uncategorized === 1 ? "" : "s"}`);
    if (o.count) list.push(`Where did my money go in ${month(o.month).split(" ")[0]}?`, "What was unusual this month?");
    list.push("What can you do?");
    return list.slice(0, o.accounts.length ? 4 : 3);
  });
  const off = () => nav.go({ kind: "setup" });
</script>

{#snippet turnOn()}
  <div class="mx-auto flex w-full max-w-[760px] justify-center"><Button onclick={off}>Turn on the assistant</Button></div>
{/snippet}

<div bind:this={root} class="mx-auto max-w-[760px]">
  <PageHeader {title}>
    {#snippet action()}
      {#if chat?.info && assistant.on}
        <Button variant="ghost" size="icon-sm" aria-label="Rename this chat" title="Rename" onclick={() => (renaming = title)}><Pencil /></Button>
      {/if}
    {/snippet}
    {#if renaming !== null}
      <!-- svelte-ignore a11y_autofocus -->
      <input
        autofocus
        aria-label="Title of this chat"
        class="h-9 w-full max-w-[760px] rounded-md border border-input bg-card px-3 outline-none focus-visible:ring-2 focus-visible:ring-ring"
        bind:value={renaming}
        onfocus={(e) => e.currentTarget.select()}
        onkeydown={(e) => {
          if (e.key === "Enter" && !e.isComposing) void rename();
          else if (e.key === "Escape") {
            e.preventDefault();
            renaming = null;
          }
        }}
      />
    {/if}
  </PageHeader>

  {#if page.chatId === null}
    <div class="flex flex-col gap-3 pt-[6vh]">
      {#if assistant.on}
        <h2 class="text-center text-xl font-semibold">What would you like to know?</h2>
      {:else}
        {@render turnOn()}
      {/if}
    </div>
  {:else if chat?.failed && !chat.messages.length}
    <ErrorState text="This chat can't be read." onretry={() => chat!.load()} />
  {:else if chat && !chat.loaded && !chat.messages.length}
    <Loading />
  {:else if chat}
    <div class="space-y-4">
      {#each turns as turn (turn.user ? turn.user.id : `answer ${turn.parts[0].turnId ?? turn.parts[0].id}`)}
        {#if turn.user}
          <div class="ml-auto flex w-fit max-w-[85%] flex-col items-end gap-1">
            {#if turn.user.attachments.length}<Attachments sent={turn.user.attachments} />{/if}
            <p class="rounded-xl border bg-card px-4 py-2 break-words whitespace-pre-wrap">{turn.user.text}</p>
          </div>
        {:else}
          <Answer parts={turn.parts!} {chat} last={turn.parts === lastAnswer} onmodel={() => askBox?.chooseModel()} />
        {/if}
      {/each}
      {#if waiting}<p role="status" class="animate-pulse text-muted-foreground">{slow ? "Loading the model…" : "Thinking…"}</p>{/if}
      {#if inline}
        <div bind:this={card} class="max-w-[760px]">
          {#key inline.id}<Question ask={inline} inline />{/key}
        </div>
      {/if}
      {#if steps.length}
        <div role="group" aria-label="Next steps" class="flex max-w-[760px] flex-wrap gap-2">
          {#each steps as step}<Button variant="outline" class="h-auto min-h-8 max-w-full py-1 whitespace-normal" onclick={() => next(step)}>{step.text}</Button>{/each}
        </div>
      {/if}
    </div>
  {/if}
</div>

<!-- The ask box is at the bottom, in a new chat too. -->
{#if page.chatId !== null || assistant.on}
  <PageBar label="Your message">
    <div class="flex w-full flex-col items-center gap-2">
      {#if inline && !cardSeen}
        <p class="flex items-center gap-2">zanto has a question. <Button variant="outline" size="sm" onclick={() => card?.scrollIntoView({ block: "center" })}>Show</Button></p>
      {/if}
      {#if page.chatId !== null && !atEnd}
        <Button variant="outline" size="sm" onclick={() => { atEnd = true; toEnd(); }}><ArrowDown /> Jump to latest</Button>
      {/if}
      {#if !assistant.on}
        {@render turnOn()}
      {:else}
        <!-- A question opens above the box, which stays. -->
        {#if boxed}
          <div class="max-h-[45vh] w-full max-w-[760px] overflow-y-auto">
            {#key boxed.id}<Question ask={boxed} />{/key}
          </div>
        {/if}
        {#if page.chatId === null}
          <div class="flex flex-wrap justify-center gap-2">
            {#if overview.data && !overview.data.accounts.length}
              <Button variant="outline" onclick={() => nav.go({ kind: "first_start" })}>Set up my finances</Button>
            {/if}
            {#each suggestions as text}<Button variant="outline" onclick={() => send(text)}>{text}</Button>{/each}
          </div>
        {/if}
        {#key page.chatId}<AskBox bind:this={askBox} chatId={page.chatId} chat={page.chatId === null ? null : chat} onsend={send} />{/key}
      {/if}
    </div>
  </PageBar>
{/if}
