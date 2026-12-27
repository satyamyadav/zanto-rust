import type { TxFilter } from "$lib/ipc";

/** Everything that can be open in the main area. Chat and Library come in phase 3. */
export type Page =
  | { kind: "overview"; month?: string; currency?: string }
  /** `part`: which page of the list, from 1. */
  | { kind: "transactions"; filter?: TxFilter; part?: number }
  | { kind: "accounts"; accountId?: number }
  | { kind: "budgets"; month?: string }
  | { kind: "import"; statementId?: number; tab?: "todo" | "imported"; group?: "statements" | "balances" | "pairs" | "unchecked" }
  | { kind: "categories"; section?: "shops" }
  | { kind: "settings"; section?: string }
  | { kind: "first_start" };

type Step = { page: Page; scroll: number };
const BACK = 50;

let steps = $state.raw<Step[]>([{ page: { kind: "overview" }, scroll: 0 }]);
let at = $state(0);
let visit = $state(0);
let scrolled = () => 0;

/** What a page shows, whatever its filters and tabs. */
const place = (page: Page) => `${page.kind} ${page.kind === "import" ? page.statementId : ""}`;

function move(to: number, list = steps) {
  steps[at].scroll = scrolled();
  steps = list;
  at = to;
  visit += 1;
}

export const nav = {
  get page() {
    return steps[at].page;
  },
  /** Where the page was scrolled to when it was left. */
  get scroll() {
    return steps[at].scroll;
  },
  /** Goes up with every change of page, not with other filters. */
  get visit() {
    return visit;
  },
  get canGoBack() {
    return at > 0;
  },
  get canGoForward() {
    return at < steps.length - 1;
  },
  go(page: Page) {
    if (JSON.stringify(page) === JSON.stringify(steps[at].page)) return;
    const list = [...steps.slice(0, at + 1), { page, scroll: 0 }].slice(-BACK - 1);
    move(list.length - 1, list);
  },
  back() {
    if (at > 0) move(at - 1);
  },
  forward() {
    if (at < steps.length - 1) move(at + 1);
  },
  /** No new step: for other filters on the same page, or a page nobody should go back to. */
  replace(page: Page) {
    if (place(page) !== place(steps[at].page)) visit += 1;
    steps = steps.with(at, { page, scroll: 0 });
  },
  /** The window says how to read its scroll position. */
  scrollFrom(read: () => number) {
    scrolled = read;
  },
};
