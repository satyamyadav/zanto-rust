import { day, month } from "$lib/format";
import { ipc, type Account, type Quality, type StatementInfo } from "$lib/ipc";
import type { Page, Place } from "$lib/stores/nav.svelte";
import { tryAct } from "./act";
import { plusDays } from "./days";
import { importFor } from "./files.svelte";
import { some, unchecked } from "./words";

/** One thing that needs the user. `go` opens exactly this thing, never just its page. */
export type Todo = { key: string; text: string; button: string; go: () => unknown; other?: { name: string; run: () => unknown }; warn?: boolean };

type Group = Extract<Page, { kind: "import" }>["group"];

/** One statement opens itself, several open their list. */
async function statements(nav: Place, group: Group, mine: (s: StatementInfo) => boolean) {
  // If this fails, the list says why.
  const all = await ipc.financeQuery("statements").catch(() => ({ statements: [] }));
  const found = all.statements.filter(mine);
  nav.go({ kind: "import", ...(found.length === 1 ? { statementId: found[0].id } : { tab: "todo" }), group });
}

/** Where a statement seems to be missing. */
export const gapTodos = (nav: Place, gaps: Quality["gaps"]): Todo[] =>
  gaps.map((gap) => ({
    key: `gap${gap.key}`, warn: true, text: `${gap.account}: a statement may be missing between ${day(gap.from)} and ${day(gap.to)}.`,
    button: "Import it", go: () => importFor(nav, gap.accountId),
    other: { name: "I know", run: () => tryAct("dismiss", { kind: "gap", key: gap.key }, "This gap no longer warns") },
  }));

/** Why the totals may still change, the most important first. `currency`: the numbers are for this one only. */
export function qualityTodos(nav: Place, { heldStatements: held, matchesWaiting: pairs, uncheckedStatements: open, gaps }: Quality, accounts: Account[], currency?: string): Todo[] {
  const list: Todo[] = [];
  if (held) list.push({ key: "held", warn: true, text: `${some(held, "statement")} ${held === 1 ? "is" : "are"} not counted yet, because the balance doesn't add up.`, button: "Check", go: () => statements(nav, "statements", (s) => s.status === "held" && (!currency || s.currency === currency)) });
  for (const a of accounts) {
    if (a.question) list.push({ key: `balance${a.id}`, warn: true, text: `${a.name}: your balance and your statement say different things.`, button: "Compare", go: () => nav.go({ kind: "import", tab: "todo", group: "balances" }) });
  }
  if (pairs) list.push({ key: "pairs", warn: true, text: `${some(pairs, "question")} about your payments ${pairs === 1 ? "waits" : "wait"} for you. Until then, everything counts.`, button: "Decide", go: () => nav.go({ kind: "import", tab: "todo", group: "pairs" }) });
  list.push(...gapTodos(nav, gaps));
  if (open) list.push({ key: "unchecked", warn: true, text: `${some(open, "statement")} ${open === 1 ? "has" : "have"} no checked balance. Compare ${open === 1 ? "it" : "them"} with your paper or PDF.`, button: "Compare", go: () => statements(nav, "unchecked", (s) => unchecked(s) && (!currency || s.currency === currency)) });
  for (const { id, name, importDue, lastStatement: last } of accounts) {
    if (importDue) list.push({ key: `due${id}`, text: `${name}: your statements end on ${day(last!.end)}.`, button: `Import ${month(plusDays(last!.end, 1).slice(0, 7))}`, go: () => importFor(nav, id) });
  }
  return list;
}
