import { getContext, setContext } from "svelte";
import { SvelteMap } from "svelte/reactivity";
import type { Block, TxFilter } from "$lib/ipc";

/** The pages that can also be open beside a chat. */
export type FinancePage =
  | { kind: "overview"; month?: string; currency?: string }
  /** `part`: which page of the list, from 1. */
  | { kind: "transactions"; filter?: TxFilter; part?: number }
  | { kind: "accounts"; accountId?: number }
  | { kind: "budgets"; month?: string }
  | { kind: "import"; statementId?: number; tab?: "todo" | "imported"; group?: "statements" | "balances" | "pairs" | "unchecked" }
  | { kind: "categories"; section?: "shops" };

/** A card of a chat, beside it. */
export type CardPage = { kind: "card"; chatId: string; block: Block };

/** Everything that can be open in the main area. */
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

type Step = { page: Page; scroll: number };
const BACK = 50;

/** What a page shows, whatever its filters and tabs. */
const subject = (page: Page) => `${page.kind} ${page.kind === "import" ? page.statementId : ""}`;

/** Where pages open, with its own way back: the main area, or the side panel of one chat. */
export class Place {
  #steps = $state.raw<Step[]>([]);
  #at = $state(0);
  #visit = $state(0);
  #scrolled: (() => number) | null = null;

  /** `id` begins the ids of the parts that exist once per place, such as the title. */
  constructor(readonly id: "page" | "side", first: Page) {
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
  go(page: Page) {
    if (JSON.stringify(page) === JSON.stringify(this.page)) return;
    const list = [...this.#steps.slice(0, this.#at + 1), { page, scroll: 0 }].slice(-BACK - 1);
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
    this.#steps = this.#steps.with(this.#at, { page, scroll: 0 });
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

const fitsBeside = (page: Page): page is FinancePage | CardPage => page.kind === "card" || isFinance(page);

/** A finance page or a card beside a chat. What can't be shown there opens in the main area. */
class Side extends Place {
  constructor(page: FinancePage | CardPage) {
    super("side", page);
  }
  go(page: Page) {
    if (fitsBeside(page)) super.go(page);
    else nav.go(page);
  }
  replace(page: Page) {
    if (fitsBeside(page)) super.replace(page);
    else nav.go(page);
  }
}

class Main extends Place {
  /** By chat; null is the new one. */
  #sides = new SvelteMap<string | null, Side>();

  constructor() {
    super("page", { kind: "overview" });
  }
  /** The side panel of the chat that is open. It comes back with its chat. */
  get side() {
    return this.page.kind === "chat" ? this.#sides.get(this.page.chatId) : undefined;
  }
  /** If this chat isn't open, the page waits with it. */
  openSide(chatId: string | null, page: FinancePage | CardPage) {
    const side = this.#sides.get(chatId);
    if (side) side.go(page);
    else this.#sides.set(chatId, new Side(page));
  }
  closeSide() {
    if (this.page.kind === "chat") this.#sides.delete(this.page.chatId);
  }
  keep() {
    super.keep();
    this.side?.keep();
  }
  replace(page: Page) {
    // The first message gives a new chat its id: the side panel stays with it.
    const side = this.side;
    if (side && this.page.kind === "chat" && this.page.chatId === null && page.kind === "chat") {
      this.#sides.delete(null);
      this.#sides.set(page.chatId, side);
    }
    super.replace(page);
  }
}

/** The main area. A page that can be in the side panel asks for `usePlace()` instead. */
export const nav = new Main();

const PLACE = Symbol("place");
export const setPlace = (place: Place) => setContext(PLACE, place);
/** Where this component is: its links open there. */
export const usePlace = () => getContext<Place | undefined>(PLACE) ?? nav;
