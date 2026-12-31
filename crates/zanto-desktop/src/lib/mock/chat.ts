// The assistant without Rust: chats in memory, and answers from a script. What a message
// contains decides what comes back:
//   not running, bad key, no credit, busy, offline, too long, timeout: that error, half-way
//   slow       a long text, for Stop
//   table      a card made by the assistant
//   aside      a text card marked to open beside the chat
//   file, site, command, delete: that question
//   form       a form in place of the ask box; "inline form": a card in the answer
//   two questions: two of them, one after the other
//   next       next steps from zanto and from the assistant
//   anything else: a step with a card from Finance, and an answer
// Each event comes `__mockDelay` ms after the last one (30 if not set).
import type { AskAnswer, Block, ChatError, ChatInfo, ChatQuestion, ErrorCode, Field, Msg, NextStep, ToolUse, TurnEvent } from "../ipc";
import { emit } from "./event";
import * as ledger from "./ledger";

type Chat = { info: ChatInfo; messages: Msg[]; deleted: boolean };
type Question = ChatQuestion extends infer A ? (A extends unknown ? Omit<A, "id" | "chatId" | "turnId" | "waiting"> : never) : never;
type Event = TurnEvent extends infer E ? (E extends unknown ? Omit<E, "chatId" | "turnId"> : never) : never;

const chats = new Map<string, Chat>();
const stops = new Map<string, () => void>();
const asked: { ask: ChatQuestion; answer: (value: AskAnswer) => void }[] = [];
let last = 0;

const changed = () => emit("data_changed", { areas: ["chats"] });
function find(id: string): Chat {
  const chat = chats.get(id);
  if (!chat || chat.deleted) throw "This chat doesn't exist any more.";
  return chat;
}
const message = (set: Partial<Msg>): Msg => ({
  id: ++last, role: "assistant", text: "", broken: false, turnId: null, state: "done", error: null, attachments: [],
  thinking: "", tools: [], blocks: [], notices: [], nextSteps: [], ...set,
});

class Stopped extends Error {}
class Failed extends Error {
  constructor(readonly error: ChatError) {
    super();
  }
}

/** One answer. Like Rust, it saves what it sends. */
class Turn {
  readonly id = `turn-${++last}`;
  private stopped = false;
  private wake = () => {};
  private part = message({ turnId: this.id });

  constructor(private chat: Chat) {
    stops.set(chat.info.id, () => {
      this.stopped = true;
      this.wake();
    });
  }

  private emit(event: Event) {
    emit(event.type, { ...event, chatId: this.chat.info.id, turnId: this.id });
  }
  private async wait<T>(until: Promise<T>): Promise<T> {
    const stop = new Promise<never>((_, reject) => (this.wake = () => reject(new Stopped())));
    if (this.stopped) this.wake();
    return Promise.race([until, stop]);
  }
  private async send(event: Event) {
    const ms = (globalThis as { __mockDelay?: number }).__mockDelay ?? 30;
    await this.wait(new Promise((r) => setTimeout(r, ms)));
    this.emit(event);
  }
  private keep() {
    const { text, tools, blocks, thinking } = this.part;
    if (text || tools.length || blocks.length || thinking) this.chat.messages.push(this.part);
    this.part = message({ turnId: this.id });
  }

  async text(all: string) {
    // A new part begins after steps.
    if (this.part.tools.length) this.keep();
    for (const text of all.match(/\S+\s*/g) ?? []) {
      await this.send({ type: "turn_text", text });
      this.part.text += text;
    }
  }
  async tool(name: string, args: ToolUse["args"], run: () => Promise<{ ok?: boolean; text: string }>) {
    const id = `call-${++last}`;
    await this.send({ type: "turn_tool", id, name, args });
    let done = { ok: false, text: "stopped by the user" };
    try {
      done = { ok: true, ...(await run()) };
    } finally {
      this.part.tools.push({ id, name, args, ...done });
      this.emit({ type: "turn_tool_done", id, ...done });
    }
  }
  async card(block: Block) {
    await this.send({ type: "turn_block", block });
    this.part.blocks.push(block);
    if (block.hasFinance) this.chat.info.sawFinance = true;
  }
  async ask(question: Question): Promise<AskAnswer> {
    const id = `ask-${++last}`;
    const ask = { ...question, id, chatId: this.chat.info.id, turnId: this.id, waiting: 0 } as ChatQuestion;
    const answered = new Promise<AskAnswer>((answer) => asked.push({ ask, answer }));
    this.chat.info.state = "needs_you";
    changed();
    if (asked.length === 1) show();
    try {
      return await this.wait(answered);
    } finally {
      close(id);
      this.chat.info.state = "running";
      changed();
    }
  }
  async nextSteps(steps: NextStep[]) {
    await this.send({ type: "turn_next_steps", steps });
    this.part.nextSteps = steps;
  }

  async run(script: (turn: Turn) => Promise<void>) {
    let state: Msg["state"] = "done";
    let error: ChatError | null = null;
    this.chat.info.state = "running";
    changed();
    try {
      await this.send({ type: "turn_started" });
      await this.send({ type: "turn_thinking", text: "The user wants to know something." });
      this.part.thinking = "The user wants to know something.";
      await script(this);
    } catch (e) {
      if (!(e instanceof Stopped || e instanceof Failed)) throw e;
      state = e instanceof Failed ? "failed" : "stopped";
      error = e instanceof Failed ? e.error : null;
    }
    this.chat.messages.push({ ...this.part, state, error });
    stops.delete(this.chat.info.id);
    this.chat.info.state = state === "failed" ? "failed" : "idle";
    this.chat.info.updatedAt = Math.floor(Date.now() / 1000);
    const usage = { inputTokens: 900, outputTokens: 60, estimated: false, context: 43 };
    this.emit({ type: "turn_ended", state, usage, ...(error && { error }) });
    changed();
  }
}

/** One question at a time, the oldest first. */
function show() {
  if (asked[0]) emit("ask", { ...asked[0].ask, waiting: asked.length - 1 });
}
function close(id: string) {
  const at = asked.findIndex((a) => a.ask.id === id);
  if (at < 0) return;
  asked.splice(at, 1);
  emit("ask_closed", { id });
  if (at === 0) show();
}

const ERRORS: Record<string, ErrorCode> = {
  "not running": "not_running", "no model": "no_model", "bad key": "bad_key", "no credit": "no_credit", busy: "busy",
  offline: "offline", "too long": "too_long", refused: "refused", timeout: "timeout", "no answer": "empty", consent: "needs_consent",
};
const QUESTIONS: Record<string, Question> = {
  file: {
    kind: "file", tool: "read_file", access: "read", path: "/mock/Documents/notes.txt", folder: "/mock/Documents",
    canAlways: true, preview: null,
  },
  site: { kind: "site", url: "https://example.com/rates?day=today", host: "example.com" },
  command: { kind: "command", command: "ls -la", folder: "/mock/House" },
  delete: { kind: "confirm", text: "Delete 3 payments, together 48.20 EUR?", yes: "Delete", no: "Keep" },
  "long list": {
    kind: "confirm", yes: "Delete", no: "Keep",
    text: `Delete 40 payments?\n${Array.from({ length: 40 }, (_, n) => `2026-12-01 Shop ${n + 1}`).join("\n")}`,
  },
};
const FIELDS: Field[] = [
  { name: "account", label: "Account", kind: "choice", required: true, options: ["Everyday", "Savings"] },
  { name: "from", label: "From", kind: "date", required: true, options: [] },
  { name: "most", label: "At most", kind: "number", required: false, options: [], value: "25" },
  { name: "note", label: "Note", kind: "text", required: false, options: [] },
];
const STEPS: NextStep[] = [
  { text: "Show these payments", from: "app", page: { page: "transactions", filter: { category: "Groceries" } } },
  { text: "Set a budget for Groceries", from: "app" },
  { text: "Compare with November", from: "assistant" },
];

function script(text: string): (turn: Turn) => Promise<void> {
  const has = (words: string) => text.toLowerCase().includes(words);
  const question = (q: Question) => async (turn: Turn) => {
    const name = q.kind === "form" ? "ask" : q.kind === "file" ? q.tool : q.kind === "site" ? "fetch_url" : q.kind === "command" ? "run_command" : "delete_transactions";
    let no = false;
    await turn.tool(name, q as unknown as ToolUse["args"], async () => {
      const answer = await turn.ask(q);
      no = answer === "no";
      // The words of `confirm` in `write.rs`, else of the permissions.
      const refused = q.kind === "confirm" ? "The user said no. Nothing was changed." : "the user didn't allow it";
      if (q.kind !== "form") return { ok: !no, text: no ? refused : JSON.stringify(answer) };
      // The words of `ask` in `assistant.rs`.
      if (no) return { text: "The user skipped the form. Don't ask again; say what you still need." };
      const given = q.fields.flatMap((f) => {
        const v = (answer as Record<string, unknown>)[f.name];
        return v === null || v === undefined || v === "" ? [] : [`${f.label}: ${v}`];
      });
      return { text: `The user answered: ${given.join(" · ")}` };
    });
    await turn.text(no ? "Then I leave it." : "Done.");
  };
  const code = Object.keys(ERRORS).find(has);
  if (code) {
    return async (turn) => {
      await turn.text("Let me think about");
      throw new Failed({ code: ERRORS[code], provider: "ollama", detail: "HTTP 503 from the mock" });
    };
  }
  if (has("slow")) return (turn) => turn.text("This is a long answer. ".repeat(100));
  if (has("two questions")) {
    return async (turn) => {
      await question(QUESTIONS.file)(turn);
      await question(QUESTIONS.site)(turn);
    };
  }
  if (has("form")) return question({ kind: "form", title: "Which payments?", fields: FIELDS, place: has("inline") ? "inline" : "box" });
  const asks = Object.keys(QUESTIONS).find(has);
  if (asks) return question(QUESTIONS[asks]);
  if (has("aside")) {
    return async (turn) => {
      await turn.card({ kind: "text", title: "Letter", origin: "assistant", hasFinance: false, side: true, data: "Dear landlord" });
      await turn.text("Here it is.");
    };
  }
  // The blocks of the tool `report`: a test puts them in `__mockBlocks`, as Rust sends them.
  const drawn = (globalThis as { __mockBlocks?: Block[] }).__mockBlocks;
  if (drawn && has("report")) {
    return async (turn) => {
      await turn.tool("report", { show: "spending" }, async () => {
        for (const block of drawn) await turn.card(structuredClone(block));
        return { text: "shown" };
      });
      await turn.text("Here it is.");
    };
  }
  if (has("table")) {
    return async (turn) => {
      await turn.tool("show", { kind: "table", title: "Trips" }, async () => {
        await turn.card({
          kind: "table", title: "Trips", origin: "assistant", hasFinance: false,
          data: {
            columns: [{ key: "place", label: "Place" }, { key: "days", label: "Days", align: "right" }],
            rows: [{ place: "Lisbon", days: 4 }, { place: "Oslo", days: 3 }],
          },
        });
        return { text: "shown" };
      });
      await turn.text("Here are your **two trips**.");
    };
  }
  return async (turn) => {
    await turn.text("Let me look.");
    await turn.tool("find_transactions", { category: "Groceries" }, async () => {
      const filter = { categories: ["Groceries"] };
      const found = await ledger.financeQuery("transactions", { filter, offset: 0, limit: 20 });
      await turn.card({
        kind: "transactions", title: "Groceries", origin: "app", asOf: ledger.TODAY, hasFinance: true, data: { filter, ...found },
      });
      return { text: `${found.total} payments` };
    });
    await turn.text("You bought groceries.\n\n- Most of it was at **one shop**.\n- It was less than last month.");
    if (has("next")) await turn.nextSteps(STEPS);
  };
}

function start(chat: Chat, text: string) {
  const turn = new Turn(chat);
  void turn.run(script(text));
  return { chatId: chat.info.id, turnId: turn.id };
}
const busy = (chat: Chat) => {
  if (stops.has(chat.info.id)) throw "This chat is still answering.";
};

export const commands = {
  send_message: (a: { chatId: string | null; text: string; attachments: Msg["attachments"]; skill?: string }) => {
    let chat = a.chatId ? find(a.chatId) : undefined;
    if (chat) busy(chat);
    else {
      const id = `chat-${++last}`;
      chat = {
        info: {
          id, title: a.text.slice(0, 60), updatedAt: Math.floor(Date.now() / 1000), archived: false, state: "idle",
          provider: null, model: null, skill: a.skill || null, sawFinance: false,
        },
        messages: [], deleted: false,
      };
      chats.set(id, chat);
    }
    chat.messages.push(message({ role: "user", text: a.text, attachments: a.attachments }));
    return start(chat, a.text);
  },
  retry_turn: (a: { chatId: string }) => {
    const chat = find(a.chatId);
    busy(chat);
    const at = chat.messages.findLastIndex((m) => m.role === "user");
    chat.messages.splice(at + 1);
    return { turnId: start(chat, chat.messages[at].text).turnId, changes: 0, canUndo: true };
  },
  stop_turn: (a: { chatId: string }) => {
    stops.get(a.chatId)?.();
    return null;
  },
  list_chats: (a: { archived: boolean; search?: string; offset: number; limit: number }) => {
    const search = a.search?.toLowerCase() ?? "";
    const found = [...chats.values()]
      .filter((c) => !c.deleted && c.info.archived === a.archived)
      .filter((c) => [c.info.title, ...c.messages.map((m) => m.text)].some((t) => t.toLowerCase().includes(search)))
      .map((c) => c.info)
      .reverse()
      .sort((x, y) => y.updatedAt - x.updatedAt);
    return { chats: found.slice(a.offset, a.offset + a.limit), total: found.length };
  },
  read_chat: (a: { chatId: string; before: number | null; limit: number }) => {
    const older = find(a.chatId).messages.filter((m) => a.before === null || m.id < a.before);
    return { messages: older.slice(-a.limit), hasMore: older.length > a.limit };
  },
  update_chat: ({ chatId, ...set }: Partial<ChatInfo> & { chatId: string }) => {
    const { info } = find(chatId);
    Object.assign(info, set);
    info.skill ||= null;
    return info;
  },
  delete_chat: (a: { chatId: string }) => {
    stops.get(a.chatId)?.();
    find(a.chatId).deleted = true;
    return null;
  },
  restore_chat: (a: { chatId: string }) => {
    chats.get(a.chatId)!.deleted = false;
    return null;
  },
  answer: (a: { id: string; value: AskAnswer }) => {
    if (asked[0]?.ask.id !== a.id) throw "This question isn't open any more.";
    asked[0].answer(a.value);
    return null;
  },
};
