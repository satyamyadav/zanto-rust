import { ipc, type Balances, type Choices, type ImportAnswer, type Imported, type PickedFile, type Preview, type StatementInfo } from "$lib/ipc";
import { nav, type Place } from "$lib/stores/nav.svelte";
import { say } from "$lib/stores/toast.svelte";
import { undo } from "./act";
import { hasPayments, some } from "./words";

export type Item = {
  path: string;
  name: string;
  accountId: number | null;
  choices: Choices;
  balances: Balances | null;
  /** The fields for them. */
  typed: { opening: string; closing: string };
  /** Never kept when the page is left. */
  password: string;
  answer: Preview | null;
  error: string | null;
  busy: boolean;
  imported: Imported | null;
};

/** What the file says, once nothing is open. */
export const resultOf = (i: Item) => (i.answer && !i.answer.problem ? i.answer.result : null);

/** Read, but the balance doesn't add up. A scan is checked in its own way. */
export const doesntAddUp = (i: Item) => !!i.answer && !i.answer.problem && !i.answer.scan && i.answer.result?.status === "held";

/** Only the user can go on with it: a question, or a password. */
export function needsAnswer({ busy, error, imported, answer }: Item) {
  if (busy || error || imported || !answer) return false;
  return answer.problem ? /password/.test(answer.problem.code) : answer.asks.length > 0;
}

/** The chosen files. They stay when the page is left. */
class Files {
  items = $state<Item[]>([]);
  importing = $state(false);
  /** Where the user came from: the next files belong to this account. */
  account = $state<number | null>(null);
  /** What the last import brought, until something else begins. */
  last = $state.raw<{ added: number; held: boolean } | null>(null);
  ready = $derived(this.items.filter((i) => !i.busy && !i.error && !i.imported && resultOf(i)));
  waiting = $derived(this.items.filter((i) => !i.imported).length);
  reading = $derived(this.items.filter((i) => i.busy).length);
  /** Their statements are being taken back: they are not to be forgotten. */
  #undoing = new Set<Item>();

  async add(choose: () => Promise<PickedFile[]>) {
    try {
      const picked = await choose();
      if (!picked.length) return;
      this.last = null;
      const open = (await ipc.financeQuery("accounts")).accounts.filter((a) => !a.closed && hasPayments(a));
      const accountId = open.find((a) => a.id === this.account)?.id ?? (open.length === 1 ? open[0].id : null);
      // A file imported earlier is read again, in place of its old result.
      const fresh = new Map(picked.filter((f) => !this.items.some((i) => i.path === f.path && !i.imported)).map((f) => [f.path, f.name]));
      if (fresh.size < picked.length) say("This file is in the list already.");
      // The new ones on top, where the user sees them.
      this.items = [
        ...[...fresh].map(([path, name]): Item => ({ path, name, accountId, choices: {}, balances: null, typed: { opening: "", closing: "" }, password: "", answer: null, error: null, busy: true, imported: null })),
        ...this.items.filter((i) => !fresh.has(i.path)),
      ];
      const added = this.items.filter((i) => fresh.has(i.path));
      let asked = 0;
      for (const item of added) {
        await this.read(item);
        // Those with a question come first. One that is being answered doesn't move.
        if (needsAnswer(item)) this.#raise(item, added, asked++);
      }
    } catch (e) {
      say(String(e));
    }
  }

  /** `item` goes after the first `n` files of `among`, but not above the one the user is in. */
  #raise(item: Item, among: Item[], n: number) {
    if (!this.items.includes(item)) return;
    const rest = this.items.filter((i) => i !== item);
    const others = rest.flatMap((i, at) => (among.includes(i) ? [at] : []));
    if (others[n] === undefined) return;
    const used = document.activeElement?.closest<HTMLElement>("[data-file]")?.dataset.file;
    const at = Math.max(others[n], rest.findIndex((i) => i.path === used) + 1);
    if (at < this.items.indexOf(item)) this.items = rest.toSpliced(at, 0, item);
  }

  async read(item: Item) {
    await this.#run(item, ipc.previewStatement);
  }

  async #run(item: Item, command: (...args: Parameters<typeof ipc.previewStatement>) => Promise<Preview | ImportAnswer>) {
    item.busy = true;
    item.error = null;
    try {
      const { path, accountId, choices, password, balances } = $state.snapshot(item) as Item;
      const answer = await command(path, accountId, choices, password || null, balances);
      item.answer = answer;
      if ("imported" in answer) item.imported = answer.imported;
    } catch (e) {
      item.error = String(e);
    } finally {
      item.busy = false;
    }
  }

  remove(item: Item) {
    this.items = this.items.filter((i) => i.path !== item.path);
  }

  importAll(): Promise<Imported[]> {
    // Oldest first: each statement is compared with the one before it.
    return this.#import([...this.ready].sort((a, b) => resultOf(a)!.start.localeCompare(resultOf(b)!.start)));
  }

  /** One file alone, to be corrected right away. null: it failed, or an import is running. */
  async importOne(item: Item): Promise<Imported | null> {
    if (this.importing || item.busy || item.imported) return null;
    const [done] = await this.#import([item]);
    // The bar's "Nothing is counted yet." would still be there after the correction.
    this.last = null;
    return done ?? null;
  }

  async #import(list: Item[]): Promise<Imported[]> {
    if (this.importing) return [];
    this.importing = true;
    const done: Imported[] = [];
    for (const item of list) {
      await this.#run(item, ipc.importStatement);
      if (!item.imported) continue;
      item.password = "";
      done.push($state.snapshot(item.imported) as Imported);
    }
    this.importing = false;
    const changes = done.flatMap((d) => d.change ?? []);
    const added = done.reduce((n, d) => n + d.added, 0);
    if (done.length) this.last = { added, held: done.some((d) => d.status === "held") };
    if (changes.length) say(added ? `${some(added, "payment")} added from ${some(done.length, "file")}` : "Nothing added to your payments yet", () => this.#undo(list, changes));
    return done;
  }

  /** Takes an import back. Its cards stay, to be imported again. */
  async #undo(list: Item[], changes: number[]) {
    const items = list.filter((i) => i.imported);
    const gone = items.map((i) => i.imported!.statementId);
    for (const item of items) this.#undoing.add(item);
    try {
      if (!(await undo(changes))) return false;
      for (const item of items) item.imported = null;
      this.last = null;
    } finally {
      for (const item of items) this.#undoing.delete(item);
    }
    // The page of one of them is open: back to where the user came from.
    if (nav.page.kind === "import" && gone.includes(nav.page.statementId!)) {
      if (nav.canGoBack) nav.back();
      else nav.replace({ kind: "import" });
    }
    return true;
  }

  /** Files whose statement is gone again: undone, removed or discarded. `known`: what was imported
   * before `statements` was loaded. */
  forget(known: number[], statements: StatementInfo[]) {
    const there = new Set(statements.map((s) => s.id));
    if (known.some((id) => !there.has(id))) {
      this.last = null;
      this.items = this.items.filter((i) => !i.imported || this.#undoing.has(i) || !known.includes(i.imported.statementId) || there.has(i.imported.statementId));
    }
  }

  get known() {
    return this.items.flatMap((i) => i.imported?.statementId ?? []);
  }

  /** The page is left. */
  leave() {
    this.account = null;
    this.last = null;
    for (const item of this.items) item.password = "";
  }
}
export const files = new Files();

/** Opens Import, with this account chosen. */
export function importFor(nav: Place, accountId?: number) {
  files.account = accountId ?? null;
  nav.go({ kind: "import" });
}
