import { getContext, setContext } from "svelte";
import { SvelteMap } from "svelte/reactivity";
import type { Block, TxFilter } from "$lib/ipc";
import { assistant } from "./assistant.svelte";

/** The pages of Finance. */
export type FinancePage =
  | { kind: "overview"; month?: string; currency?: string }
  /** `part`: which page of the list, from 1. */
  | { kind: "transactions"; filter?: TxFilter; part?: number }
  | { kind: "accounts"; accountId?: number }
  | { kind: "budgets"; month?: string }
  | { kind: "import"; statementId?: number; tab?: "todo" | "imported"; group?: "statements" | "balances" | "pairs" | "unchecked"; back?: "files" | "first_start" }
  | { kind: "categories"; section?: "shops" };

/** A card of a chat, on a page of its own. */
export type CardPage = { kind: "card"; chatId: string; block: Block };

/** Everything that can be opened. `chat` goes to the chat column, all others to the app column. */
export type Page =
  | FinancePage
  | CardPage
  | { kind: "library"; itemId?: number }
  | { kind: "settings"; section?: string }
  /** Turning on the assistant. */
  | { kind: "setup" }
  | { kind: "first_start" }
  /** null: a new chat. */
  | { kind: "chat"; chatId: string | null };

const FINANCE: Record<FinancePage["kind"], true> = { overview: true, transactions: true, accounts: true, budgets: true, import: true, categories: true };
const isFinance = (page: Page): page is FinancePage => page.kind in FINANCE;

/** The two columns beside the menu. */
export type Column = "chat" | "page";
type ChatPage = Extract<Page, { kind: "chat" }>;

type Step = { page: Page; scroll: number; fromChat?: boolean };
const BACK = 50;

/** What a page shows, whatever its filters and tabs. */
const subject = (page: Page) => `${page.kind} ${page.kind === "import" ? page.statementId : ""}`;

/** What one column shows, with its own way back. */
export class Place {
  #steps = $state.raw<Step[]>([]);
  #at = $state(0);
  #visit = $state(0);
  #scrolled: (() => number) | null = null;
  /** Goes up when the column is asked for what it shows already: the cursor goes there. */
  refocus = $state(0);

  /** `id` begins the ids of the parts that exist once per column, such as the title. */
  constructor(readonly id: Column, first: Page) {
    this.#steps = [{ page: first, scroll: 0 }];
  }
  get page() {
    return this.#steps[this.#at].page;
  }
  /** Where the page was scrolled to when it was left. */
  get scroll() {
    return this.#steps[this.#at].scroll;
  }
  /** Goes up with every change of page, not with other filters. */
  get visit() {
    return this.#visit;
  }
  get canGoBack() {
    return this.#at > 0;
  }
  get canGoForward() {
    return this.#at < this.#steps.length - 1;
  }
  /** A chat opened what is shown, and there is something to go back to. */
  get fromChat() {
    return !!this.#steps[this.#at].fromChat && this.canGoBack;
  }
  go(page: Page) {
    this.step(page);
  }
  protected step(page: Page, fromChat = false) {
    if (JSON.stringify(page) === JSON.stringify(this.page)) return;
    const list = [...this.#steps.slice(0, this.#at + 1), { page, scroll: 0, fromChat }].slice(-BACK - 1);
    this.#move(list.length - 1, list);
  }
  back() {
    if (this.canGoBack) this.#move(this.#at - 1);
  }
  forward() {
    if (this.canGoForward) this.#move(this.#at + 1);
  }
  /** No new step: for other filters on the same page, or a page nobody should go back to. */
  replace(page: Page) {
    if (subject(page) !== subject(this.page)) this.#visit += 1;
    this.#steps = this.#steps.with(this.#at, { ...this.#steps[this.#at], page, scroll: 0 });
  }
  /** The window says how to read the scroll position, while this place is shown. */
  scrollFrom(read: (() => number) | null) {
    this.#scrolled = read;
  }
  /** Remembers the scroll position before the page goes. */
  keep() {
    if (this.#scrolled) this.#steps[this.#at].scroll = this.#scrolled();
  }
  #move(to: number, list = this.#steps) {
    this.keep();
    this.#steps = list;
    this.#at = to;
    this.#visit += 1;
  }
}

/** The chat column. A link to a page, in a chat, opens in the app column. */
class ChatColumn extends Place {
  constructor() {
    super("chat", { kind: "chat", chatId: null });
  }
  go(page: Page) {
    nav.go(page);
  }
  replace(page: Page) {
    nav.replace(page);
  }
  open(page: ChatPage) {
    this.step(page);
  }
  put(page: ChatPage) {
    super.replace(page);
  }
}

const HIDDEN = "zanto-hidden-column";
const isColumn = (value: unknown): value is Column => value === "chat" || value === "page";

/** The app column, and which columns are in view. */
class Main extends Place {
  readonly chat = new ChatColumn();
  /** No room for both columns: one at a time. The window says so. */
  narrow = $state(false);
  /** The one in view while there is room for one. */
  view = $state<Column>("page");
  /** The one the user has hidden, while there is room for both. */
  hidden = $state<Column | null>(null);
  /** Pages a chat opened while another chat was in view. */
  #waiting = new SvelteMap<string | null, FinancePage | CardPage>();

  constructor() {
    super("page", { kind: "overview" });
    const saved = localStorage.getItem(HIDDEN);
    if (isColumn(saved)) this.hidden = saved;
  }
  /** The chat in the chat column; null: a new one. */
  get chatId() {
    return (this.chat.page as ChatPage).chatId;
  }
  /** Without the assistant there is a chat column only while an old chat is read. */
  get hasChat() {
    return assistant.on || this.chatId !== null;
  }
  shows(column: Column) {
    if (!this.hasChat) return column === "page";
    return this.narrow ? this.view === column : this.hidden !== column;
  }
  /** null: both. */
  hide(column: Column | null) {
    this.hidden = column;
    localStorage.setItem(HIDDEN, column ?? "");
  }
  show(column: Column) {
    this.view = column;
    if (this.hidden === column) this.hide(null);
  }
  go(page: Page) {
    if (page.kind !== "chat") {
      this.show("page");
      return super.go(page);
    }
    const same = page.chatId === this.chatId;
    this.chat.open(page);
    this.show("chat");
    if (same) this.chat.refocus += 1;
    this.#openWaiting();
  }
  back() {
    if (this.canGoBack) this.show("page");
    super.back();
  }
  replace(page: Page) {
    if (page.kind !== "chat") return super.replace(page);
    this.chat.put(page);
    // The setup is done: it opens a new chat.
    if (this.page.kind === "setup") {
      super.replace({ kind: "overview" });
      this.show("chat");
    }
    this.#openWaiting();
  }
  /** What a chat opens. If that chat isn't in view, the page waits with it. */
  openBeside(chatId: string | null, page: FinancePage | CardPage) {
    if (chatId !== this.chatId) return void this.#waiting.set(chatId, page);
    this.show("page");
    this.step(page, true);
  }
  #openWaiting() {
    const page = this.#waiting.get(this.chatId);
    if (!page) return;
    this.#waiting.delete(this.chatId);
    if (this.hidden === "page") this.hide(null);
    this.step(page, true);
  }
  keep() {
    super.keep();
    this.chat.keep();
  }
  /** What a message says about the page beside it: its name, month and filters. No amounts,
   * also not one that was searched for. */
  lookingAt(): object | null {
    const page = this.page;
    if (!isFinance(page) || (!this.narrow && this.hidden === "page")) return null;
    const month = "month" in page ? page.month : undefined;
    if (page.kind !== "transactions" || !page.filter) return { page: page.kind, ...(month && { month }) };
    const { min, max, text, ...filter } = $state.snapshot(page.filter);
    return { page: page.kind, filter: { ...filter, ...(text && !/\d/.test(text) && { text }) } };
  }
}

/** The app column. A part of a page asks for `usePlace()` instead. */
export const nav = new Main();

const PLACE = Symbol("place");
export const setPlace = (place: Place) => setContext(PLACE, place);
/** Where this component is: its links open there. */
export const usePlace = () => getContext<Place | undefined>(PLACE) ?? nav;
