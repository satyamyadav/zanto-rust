// One `Chat` per open chat. It lives as long as the window, so an answer goes on while
// another page is open. Events go to it by `chatId`.
import { SvelteMap } from "svelte/reactivity";
import { ipc, type Attachment, type ChatInfo, type ChatQuestion, type Msg, type PageLink, type TurnEvent } from "$lib/ipc";
import { chats } from "./chats.svelte";
import { nav, type FinancePage } from "./nav.svelte";
import { say } from "./toast.svelte";

/** `lookingAt`: the page beside the chat when it was written. */
export type Waiting = { text: string; attachments: Attachment[]; lookingAt?: object | null };

const message = (set: Partial<Msg>): Msg => ({
  id: 0, role: "assistant", text: "", broken: false, turnId: null, state: "done", error: null, attachments: [],
  thinking: "", tools: [], blocks: [], notices: [], nextSteps: [], ...set,
});
let made = 0;
/** A step that hasn't ended has no `ok` yet. */
export const RUNNING = undefined as unknown as boolean;

export class Chat {
  info = $state.raw<ChatInfo | null>(null);
  messages = $state.raw<Msg[]>([]);
  hasMore = $state(false);
  loaded = $state(false);
  failed = $state(false);
  /** The parts of the answer that is running. */
  live = $state<Msg[]>([]);
  running = $state(false);
  /** Percent of the window, from the last answer since zanto was opened. */
  context = $state<number | null>(null);
  queue = $state<Waiting[]>([]);
  /** After Stop or an error, waiting messages stay until "Send now". */
  paused = $state(false);
  /** The answer had changed something: ask before running it again. */
  again = $state.raw<{ changes: number; canUndo: boolean } | null>(null);
  #turn: string | null = null;
  /** The whole running answer was seen, so what is saved of it isn't shown twice. */
  #whole = $state(false);

  /** How many answers have ended. */
  ends = 0;

  constructor(readonly id: string) {}

  get shown() {
    if (!this.#whole) return [...this.messages, ...this.live];
    return [...this.messages.filter((m) => m.role === "user" || m.turnId !== this.#turn), ...this.live];
  }

  async load() {
    this.failed = false;
    try {
      this.info = chats.list.find((c) => c.id === this.id) ?? (await ipc.updateChat(this.id, {}));
      const read = await ipc.readChat(this.id, null, Math.max(40, this.messages.length));
      this.messages = read.messages;
      this.hasMore = read.hasMore;
      if (this.info.state === "running" || this.info.state === "needs_you") this.running = true;
      this.loaded = true;
    } catch (e) {
      console.error(e);
      this.failed = true;
    }
  }
  async older() {
    const first = this.messages[0];
    if (!first || !this.hasMore) return;
    const read = await ipc.readChat(this.id, first.id, 40);
    if (this.messages[0] !== first) return;
    this.messages = [...read.messages, ...this.messages];
    this.hasMore = read.hasMore;
  }

  /** Adds what the user sent. The answer comes with the events. */
  sent(text: string, attachments: Attachment[]) {
    this.messages = [...this.messages, message({ id: --made, role: "user", text, attachments })];
  }
  async send(text: string, attachments: Attachment[] = [], lookingAt = nav.lookingAt()) {
    if (this.running) {
      this.queue.push({ text, attachments, lookingAt });
      return true;
    }
    this.running = true;
    this.paused = false;
    this.again = null;
    let own: number | undefined;
    try {
      await ready;
      // Writing in an archived chat brings it back.
      if (this.info?.archived) this.info = await ipc.updateChat(this.id, { archived: false });
      this.sent(text, attachments);
      own = made;
      await ipc.sendMessage(this.id, text, attachments, lookingAt);
      return true;
    } catch (e) {
      this.running = false;
      this.messages = this.messages.filter((m) => m.id !== own);
      say(String(e));
      return false;
    }
  }
  sendWaiting() {
    this.paused = false;
    const next = this.queue.shift();
    if (next) void this.send(next.text, next.attachments, next.lookingAt);
  }
  async stop() {
    this.paused = this.queue.length > 0;
    await ipc.stopTurn(this.id).catch((e) => say(String(e)));
  }
  async retry(changes: "undo" | "keep" | null = null) {
    this.again = null;
    // Before the events of the new answer come.
    const before = this.messages;
    const last = before.findLastIndex((m) => m.role === "user");
    this.running = true;
    this.messages = before.slice(0, last + 1);
    try {
      await ready;
      const answer = await ipc.retryTurn(this.id, changes);
      if (answer.turnId !== null) return;
      this.again = { changes: answer.changes, canUndo: answer.canUndo };
    } catch (e) {
      say(String(e));
    }
    this.running = false;
    this.messages = before;
  }

  on(event: TurnEvent) {
    if (event.type === "turn_started") {
      this.#turn = event.turnId;
      this.#whole = true;
      this.live = [];
      this.running = true;
      return;
    }
    if (event.type === "turn_ended") {
      this.context = event.usage.context;
      return void this.#end(event.state);
    }
    this.running = true;
    let part = this.live.at(-1);
    // A new part begins with text after steps.
    if (!part || (event.type === "turn_text" && part.tools.length)) {
      this.live.push(message({ id: --made, turnId: event.turnId }));
      part = this.live.at(-1)!;
    }
    if (event.type === "turn_text") part.text += event.text;
    else if (event.type === "turn_text_dropped") part.text = "";
    else if (event.type === "turn_thinking") part.thinking += event.text;
    else if (event.type === "turn_tool") part.tools.push({ id: event.id, name: event.name, args: event.args, ok: RUNNING, text: "" });
    else if (event.type === "turn_tool_done") {
      const tool = this.live.flatMap((m) => m.tools).find((t) => t.id === event.id);
      if (tool) Object.assign(tool, { ok: event.ok, text: event.text });
    } else if (event.type === "turn_block") {
      part.blocks.push(event.block);
      if (event.block.side) nav.openBeside(this.id, { kind: "card", chatId: this.id, block: event.block });
    }
    else if (event.type === "turn_notice") part.notices.push({ kind: event.kind, text: event.text });
    else if (event.type === "turn_next_steps") part.nextSteps = event.steps;
  }
  async #end(state: Msg["state"]) {
    this.ends++;
    if (!(nav.chatId === this.id && nav.shows("chat"))) chats.unseen.add(this.id);
    await this.load();
    this.live = [];
    this.#whole = false;
    this.running = false;
    if (state !== "done") this.paused = this.queue.length > 0;
    else if (!this.paused) this.sendWaiting();
  }
}

const open = new SvelteMap<string, Chat>();
export function chatOf(id: string): Chat {
  let chat = open.get(id);
  if (!chat) open.set(id, (chat = new Chat(id)));
  return chat;
}
/** Without making one: for the list. */
export const openChat = (id: string) => open.get(id);

/** The first message makes the chat. */
export async function startChat(text: string, attachments: Attachment[] = [], lookingAt: object | null = null, skill?: string): Promise<Chat> {
  await ready;
  const { chatId } = await ipc.sendMessage(null, text, attachments, lookingAt, skill);
  const chat = chatOf(chatId);
  // A fast failure can end before this answers: then the chat has been read already.
  if (!chat.ends) {
    chat.sent(text, attachments);
    // Events may have come already; the message stands before them.
    chat.running = true;
    chat.loaded = true;
  }
  void ipc.updateChat(chatId, {}).then((info) => (chat.info = info));
  return chat;
}

/** Questions that wait, in the order they came. */
export const asks = $state<{ list: ChatQuestion[] }>({ list: [] });
/** null: a question caused by a screen; the window shows it, wherever the user is. */
export const askFor = (chatId: string | null) => asks.list.find((a) => a.chatId === chatId);

const PAGES: PageLink["page"][] = ["overview", "transactions", "accounts", "budgets", "import", "categories"];
/** A page the assistant or a next step names, with the names as the user knows them. */
export async function toPage({ page, filter = {} }: PageLink): Promise<FinancePage | null> {
  if (!PAGES.includes(page)) return null;
  const { month, text, category, account } = filter;
  if (page === "overview" || page === "budgets") return { kind: page, month };
  if (page === "transactions") {
    const accounts = account ? (await ipc.financeQuery("accounts")).accounts : [];
    const found = accounts.find((a) => a.name === account);
    const days = month && { from: `${month}-01`, to: `${month}-${new Date(+month.slice(0, 4), +month.slice(5), 0).getDate()}` };
    return { kind: page, filter: { ...days, text, ...(category && { categories: [category] }), ...(found && { accountIds: [found.id] }) } };
  }
  return { kind: page };
}

const ready = Promise.all([
  ipc.onTurn((event) => chatOf(event.chatId).on(event)),
  ipc.onAsk((ask) => (asks.list = [...asks.list.filter((a) => a.id !== ask.id), ask])),
  ipc.onAskClosed((id) => (asks.list = asks.list.filter((a) => a.id !== id))),
  ipc.onOpenPage(async (link) => {
    const page = await toPage(link);
    if (page) nav.openBeside(link.chatId, page);
  }),
]);
