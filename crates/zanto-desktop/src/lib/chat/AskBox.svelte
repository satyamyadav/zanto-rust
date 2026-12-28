<script lang="ts">
  import { tick } from "svelte";
  import { Button } from "$lib/components/ui/button";
  import { ipc, type Attachment, type Skill } from "$lib/ipc";
  import { assistant, where } from "$lib/stores/assistant.svelte";
  import type { Chat } from "$lib/stores/chat.svelte";
  import { draft } from "$lib/stores/drafts.svelte";
  import { live } from "$lib/stores/live.svelte";
  import { nav } from "$lib/stores/nav.svelte";
  import { say } from "$lib/stores/toast.svelte";
  import ArrowUp from "@lucide/svelte/icons/arrow-up";
  import Square from "@lucide/svelte/icons/square";
  import X from "@lucide/svelte/icons/x";
  import Attachments, { type Chip } from "./Attachments.svelte";
  import QueueList from "./QueueList.svelte";

  /** `onsend` answers false if it didn't work: then the text comes back. */
  /** `focus`: whether a new page puts the cursor here. */
  let { chatId, chat, onsend, onmodel, focus = true }: {
    chatId: string | null;
    chat: Chat | null;
    /** `skill`: only for a new chat. */
    onsend: (text: string, attachments: Attachment[], skill?: string) => Promise<boolean>;
    /** "Choose another model". */
    onmodel?: () => void;
    focus?: boolean;
  } = $props();

  const LONG = 2000;
  const message = $derived(draft(`composer:${chatId ?? "new"}`, { text: "", pasted: [] as string[], attachments: [] as Chip[], skill: undefined as string | undefined }));
  const empty = $derived(!message.value.text.trim() && !message.value.pasted.length);
  const label = $derived(where(chat?.info?.provider ?? assistant.provider));
  let field = $state<HTMLTextAreaElement>();
  let opened = $state<number | null>(null);

  // ── Files ──
  let files = $state<ReturnType<typeof Attachments>>();
  let ready = $state(true);
  let seesPictures = $state<boolean | null>(null);
  const hasPicture = $derived(message.value.attachments.some((a) => a.isImage));
  $effect(() => {
    const provider = chat?.info?.provider ?? assistant.provider;
    const model = chat?.info?.model ?? assistant.model;
    seesPictures = null;
    if (!hasPicture || !provider) return;
    ipc.listModels(provider).then((a) => (seesPictures = a.models.find((m) => m.name === model)?.images ?? null), () => {});
  });

  // ── Skills: "/" as the first character ──
  const settings = live(ipc.getSettings, "settings");
  const skill = $derived(chat ? chat.info?.skill : (message.value.skill ?? settings.data?.lastSkill));
  let skills = $state.raw<Skill[]>([]);
  const slash = $derived(message.value.text.startsWith("/"));
  // Read again each time the menu opens: skills are files.
  $effect(() => {
    slash;
    skill;
    ipc.listSkills().then((found) => (skills = found), () => {});
  });
  let closed = $state(false);
  let at = $state(0);
  const matches = $derived.by(() => {
    if (!slash || closed) return [];
    const typed = message.value.text.slice(1).toLowerCase();
    return skills.filter((s) => s.name.toLowerCase().includes(typed));
  });
  $effect(() => {
    message.value.text;
    at = 0;
    if (!slash) closed = false;
  });
  /** An empty id takes the skill away. */
  async function choose(id: string) {
    if (!chat) return void (message.value.skill = id);
    try {
      chat.info = await ipc.updateChat(chat.id, { skill: id });
    } catch (e) {
      say(String(e));
    }
  }
  function pick(s: Skill) {
    message.value.text = "";
    void choose(s.id);
    field?.focus();
  }

  // ── Files: "@" after a space ──
  // shortcut: only at the end of the text; follow the cursor if someone needs it in the middle.
  const AT = /(?<= )@([^\s@]*)$/;
  const typed = $derived(message.value.text.match(AT)?.[1]);
  let listed = $state.raw<{ typed: string; paths: string[] }>({ typed: "", paths: [] });
  let shut = $state(false);
  let on = $state(0);
  $effect(() => {
    const now = typed;
    on = 0;
    if (now === undefined) return void (shut = false);
    ipc.listFiles(now).then((paths) => now === typed && (listed = { typed: now, paths }), () => {});
  });
  const found = $derived(!shut && typed !== undefined && listed.typed === typed ? listed.paths : []);
  function insert(path: string) {
    message.value.text = message.value.text.replace(AT, () => `${path} `);
    field?.focus();
  }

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
    if (empty || !ready) return;
    const value = message.value;
    const { text, pasted, attachments, skill } = $state.snapshot(value);
    Object.assign(value, { text: "", pasted: [], attachments: [], skill: undefined });
    opened = null;
    const sent = await onsend([text, ...pasted].filter((t) => t.trim()).join("\n\n"), attachments, chat ? undefined : skill);
    if (!sent && !value.text) Object.assign(value, { text, pasted, attachments, skill });
  }
  function onkeydown(e: KeyboardEvent) {
    // One menu at a time: "/" wins.
    const count = matches.length || found.length;
    if (count && !e.isComposing) {
      const move = { ArrowDown: 1, ArrowUp: -1 }[e.key];
      if (move && matches.length) at = (at + move + count) % count;
      else if (move) on = (on + move + count) % count;
      else if (e.key === "Escape") matches.length ? (closed = true) : (shut = true);
      else if ((e.key === "Enter" && !e.shiftKey) || e.key === "Tab") matches.length ? pick(matches[at]) : insert(found[on]);
      else return;
      e.preventDefault();
      e.stopPropagation();
      return;
    }
    // Enter that confirms a Japanese or Chinese word doesn't send.
    if (e.key !== "Enter" || e.shiftKey || e.isComposing || e.keyCode === 229) return;
    e.preventDefault();
    void send();
  }
  function onpaste(e: ClipboardEvent) {
    files?.paste(e);
    if (e.defaultPrevented) return;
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
  <Attachments
    bind:this={files}
    bind:items={message.value.attachments}
    bind:ready
    {seesPictures}
    {onmodel}
    drops={nav.page.kind !== "import" && nav.side?.page.kind !== "import"}
    {skills}
    onskill={(s) => choose(s.id)}
  />
  {#if skill}
    {@const found = skills.find((s) => s.id === skill)}
    <div class="flex w-fit items-center gap-1 rounded-lg border bg-card py-1 pr-1 pl-2 text-xs">
      <span>Skill: {found?.name ?? skill.slice(skill.indexOf(":") + 1)}{!found && skills.length ? " (not found)" : ""}</span>
      <Button variant="ghost" size="icon-xs" aria-label="Remove the skill" onclick={() => choose("")}><X /></Button>
    </div>
  {/if}
  {#if matches.length}
    <div role="listbox" aria-label="Skills" id="skill-menu" class="max-h-40 overflow-y-auto rounded-lg border bg-card p-1">
      {#each matches as s, i (s.id)}
        <button type="button" role="option" aria-selected={i === at} class={["flex w-full gap-3 rounded-md px-2 py-1 text-left", i === at && "bg-secondary"]} onclick={() => pick(s)}>
          <span class="flex-1 truncate">{s.name}</span>
          <span class="text-muted-foreground">{s.place === "own" ? "Yours" : "House"}</span>
        </button>
      {/each}
    </div>
  {/if}
  {#if found.length && !matches.length}
    <div role="listbox" aria-label="Files" class="max-h-40 overflow-y-auto rounded-lg border bg-card p-1">
      {#each found as path, i (path)}
        <button type="button" role="option" aria-selected={i === on} class={["flex w-full gap-3 rounded-md px-2 py-1 text-left", i === on && "bg-secondary"]} onclick={() => insert(path)}>
          <span class="truncate">{path.slice(path.lastIndexOf("/") + 1)}</span>
          <span class="min-w-0 flex-1 truncate text-muted-foreground">{path.slice(0, path.lastIndexOf("/"))}</span>
        </button>
      {/each}
    </div>
  {/if}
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
      <Button size="icon" aria-label="Send" title="Send" disabled={empty || !ready} onclick={send}><ArrowUp /></Button>
    {/if}
  </div>
  {#if label}<p class="px-1 text-xs text-muted-foreground">{label}</p>{/if}
</div>
