<script lang="ts">
  import { tick } from "svelte";
  import { Button } from "$lib/components/ui/button";
  import type { Attachment } from "$lib/ipc";
  import { assistant, where } from "$lib/stores/assistant.svelte";
  import type { Chat } from "$lib/stores/chat.svelte";
  import { draft } from "$lib/stores/drafts.svelte";
  import ArrowUp from "@lucide/svelte/icons/arrow-up";
  import Square from "@lucide/svelte/icons/square";
  import X from "@lucide/svelte/icons/x";
  import QueueList from "./QueueList.svelte";

  /** `onsend` answers false if it didn't work: then the text comes back. */
  /** `focus`: whether a new page puts the cursor here. */
  let { chatId, chat, onsend, focus = true }: {
    chatId: string | null;
    chat: Chat | null;
    onsend: (text: string, attachments: Attachment[]) => Promise<boolean>;
    focus?: boolean;
  } = $props();

  const LONG = 2000;
  const message = $derived(draft(`composer:${chatId ?? "new"}`, { text: "", pasted: [] as string[], attachments: [] as Attachment[] }));
  const empty = $derived(!message.value.text.trim() && !message.value.pasted.length);
  const label = $derived(where(chat?.info?.provider ?? assistant.provider));
  let field = $state<HTMLTextAreaElement>();
  let opened = $state<number | null>(null);

  /** A next step of the assistant only fills the box. */
  export async function fill(text: string) {
    message.value.text = text;
    await tick();
    field?.focus();
  }

  $effect(() => {
    message.value.text;
    if (!field) return;
    field.style.height = "auto";
    const line = parseFloat(getComputedStyle(field).lineHeight);
    // Ten lines, then it scrolls. 0: not in the window yet.
    if (field.scrollHeight) field.style.height = `${Math.min(field.scrollHeight, line * 10 + 24)}px`;
  });

  async function send() {
    if (empty) return;
    const value = message.value;
    const { text, pasted, attachments } = $state.snapshot(value);
    Object.assign(value, { text: "", pasted: [], attachments: [] });
    opened = null;
    const sent = await onsend([text, ...pasted].filter((t) => t.trim()).join("\n\n"), attachments);
    if (!sent && !value.text) Object.assign(value, { text, pasted, attachments });
  }
  function onkeydown(e: KeyboardEvent) {
    // Enter that confirms a Japanese or Chinese word doesn't send.
    if (e.key !== "Enter" || e.shiftKey || e.isComposing || e.keyCode === 229) return;
    e.preventDefault();
    void send();
  }
  function onpaste(e: ClipboardEvent) {
    const text = e.clipboardData?.getData("text/plain") ?? "";
    if (text.length <= LONG) return;
    e.preventDefault();
    message.value.pasted.push(text);
  }
  async function edit(waiting: { text: string; attachments: Attachment[] }) {
    message.value.text = [message.value.text, waiting.text].filter(Boolean).join("\n");
    message.value.attachments.push(...waiting.attachments);
    await tick();
    field?.focus();
  }
</script>

<div class="mx-auto flex w-full max-w-[760px] flex-col gap-2">
  {#if chat}<QueueList {chat} onedit={edit} />{/if}
  <!-- Package 3c: `Attachments.svelte` goes here (chips, drop, pasted pictures, the "+" button). -->
  {#each message.value.pasted as pasted, i}
    <div class="rounded-lg border bg-card p-2">
      <div class="flex items-center gap-2">
        <button type="button" class="flex-1 text-left underline" aria-expanded={opened === i} onclick={() => (opened = opened === i ? null : i)}>
          Pasted text, {pasted.length.toLocaleString("en")} characters
        </button>
        {#if opened === i}
          <Button variant="outline" size="sm" onclick={() => { message.value.text += pasted; message.value.pasted.splice(i, 1); opened = null; }}>Back into the text</Button>
        {/if}
        <Button variant="ghost" size="icon-sm" aria-label="Remove pasted text" onclick={() => { message.value.pasted.splice(i, 1); opened = null; }}><X /></Button>
      </div>
      {#if opened === i}
        <textarea aria-label="Pasted text" rows="5" class="mt-2 w-full resize-none rounded-md border border-input bg-background p-2" bind:value={message.value.pasted[i]}></textarea>
      {/if}
    </div>
  {/each}
  <div class="flex items-end gap-2 rounded-xl border border-input bg-card py-2 pr-2 pl-4 focus-within:ring-2 focus-within:ring-ring">
    <textarea
      bind:this={field}
      data-focus={focus ? "" : undefined}
      rows="1"
      aria-label="Message"
      placeholder="Ask about your money…"
      class="block min-w-0 flex-1 resize-none self-center bg-transparent py-1 leading-6 outline-none placeholder:text-muted-foreground"
      bind:value={message.value.text}
      {onkeydown}
      {onpaste}
    ></textarea>
    {#if chat?.running}
      <!-- What is typed waits; Enter adds it to the list. -->
      <Button size="icon" variant="secondary" aria-label="Stop" title="Stop" onclick={() => chat.stop()}><Square /></Button>
    {:else}
      <Button size="icon" aria-label="Send" title="Send" disabled={empty} onclick={send}><ArrowUp /></Button>
    {/if}
  </div>
  {#if label}<p class="px-1 text-xs text-muted-foreground">{label}</p>{/if}
</div>
