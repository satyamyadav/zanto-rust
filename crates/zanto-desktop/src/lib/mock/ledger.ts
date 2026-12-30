// The finance backend with the names and shapes of `ipc.ts`, for the pages from 1e on.
// It starts with the answers in `contract/fixtures/finance/` and keeps changes in memory.
// Rust has the real rules; here they are short, but totals always equal the rows.

import type {
  Account, ActionAnswer, Balances, Break, Budget, Change, Choices, FinanceActions, FinanceAnswers, FinanceQueries, Goal,
  ImportAnswer, Imported, LeftToSpend, Match, Money, Overview, Preview, PrintedRow, Quality, Rate, ReadFile, Shop, Statement,
  StatementInfo, StatementRow, Subscription, Sum, Tx, TxFields, TxFilter,
} from "../ipc";
import accountsFile from "../../../contract/fixtures/finance/accounts.json" with { type: "json" };
import budgetsFile from "../../../contract/fixtures/finance/budgets.json" with { type: "json" };
import categoriesFile from "../../../contract/fixtures/finance/categories.json" with { type: "json" };
import goalsFile from "../../../contract/fixtures/finance/goals.json" with { type: "json" };
import reviewsFile from "../../../contract/fixtures/finance/reviews.json" with { type: "json" };
import rulesFile from "../../../contract/fixtures/finance/rules.json" with { type: "json" };
import settingsFile from "../../../contract/fixtures/finance/money_settings.json" with { type: "json" };
import scanPageFile from "../../../contract/fixtures/finance/scan_page.json" with { type: "json" };
import statementFile from "../../../contract/fixtures/finance/statement.json" with { type: "json" };
import statementsFile from "../../../contract/fixtures/finance/statements.json" with { type: "json" };
import subscriptionsFile from "../../../contract/fixtures/finance/subscriptions.json" with { type: "json" };
import transactionsFile from "../../../contract/fixtures/finance/transactions.json" with { type: "json" };

/** The fixtures are from this day. */
export const TODAY = "2026-12-20";

type Row = Omit<Tx, "shop" | "currency" | "kind" | "account" | "statement" | "transfer"> & {
  statements: NonNullable<Tx["statement"]>[]; // the same payment can be in two files
  pair: number | null; // the transfer
  afterAnchor: boolean; // typed on the balance's day, after the balance
};
type StoredAccount = Pick<Account, "id" | "name" | "type" | "currency" | "closed" | "question"> & {
  anchor: { date: string; amount: number; typedToday: boolean; fromStatement?: boolean } | null;
  /** Deposit or investment only: the typed balances, one per day. */
  typed?: Record<string, number>;
};
type StoredStatement = Omit<StatementInfo, "account" | "currency" | "rowCount"> & Pick<Statement, "opening" | "closing" | "rows"> & Partial<Pick<Statement, "notes" | "openingOk" | "closingOk">>;
type State = {
  nextId: number;
  rows: Row[];
  accounts: StoredAccount[];
  statements: StoredStatement[];
  matches: (Omit<Match, "first" | "second"> & { first: number; second: number })[];
  /** Payments that were answered "different" or "keep": never asked about as typed ones. */
  answered: number[];
  /** Deleted payments of statements. They still are the statement's line. */
  deleted: Row[];
  budgets: Pick<Budget, "id" | "category" | "currency" | "limit">[];
  goals: Pick<Goal, "id" | "name" | "kind" | "accountId" | "target" | "targetDate">[];
  categories: { id: number; name: string; type: "income" | "expense" }[];
  rules: { id: number; contains: string; category: string }[];
  rates: Rate[];
  subscriptions: Subscription[]; // shortcut: not found by a rule, but kept as in the fixture
  gaps: Quality["gaps"]; // shortcut: as in the fixture
  layouts: number[];
  currency: string | null;
  monthlyIncome: number | null;
};

// ── Small helpers ────────────────────────────────────────────────────────────

/** How many decimals its amounts have: 2 for most, 0 for JPY, 3 for KWD. */
const decimals = (currency: string) => new Intl.NumberFormat("en", { style: "currency", currency }).resolvedOptions().maximumFractionDigits!;
/** Takes off the noise of adding floats. No currency has more than 3 decimals, so a sum of one
 * currency keeps all of its own. What is divided or converted needs `currency`. */
const round = (n: number, currency?: string) => {
  const unit = 10 ** (currency ? decimals(currency) : 3);
  return Math.round(n * unit) / unit;
};
const total = (list: number[]) => round(list.reduce((a, b) => a + b, 0));
const signed = (r: { direction: string | null; amount: number }) => (r.direction === "in" ? r.amount : -r.amount);
const newest = (a: { date: string; id: number }, b: { date: string; id: number }) => b.date.localeCompare(a.date) || b.id - a.id;
const group = <T,>(list: T[], key: (t: T) => string) => {
  const out = new Map<string, T[]>();
  for (const t of list) out.set(key(t), [...(out.get(key(t)) ?? []), t]);
  return out;
};
function plusDays(date: string, days: number): string {
  const d = new Date(`${date}T00:00:00Z`);
  d.setUTCDate(d.getUTCDate() + days);
  return d.toISOString().slice(0, 10);
}
/** `n` months, the last one is `end`. */
/** Months since year 0. */
const monthNumber = (month: string) => Number(month.slice(0, 4)) * 12 + Number(month.slice(5, 7)) - 1;
/** `by`: so many months after `end`. */
function monthsUpTo(end: string, n: number, by = 0): string[] {
  const last = monthNumber(end) + by;
  return Array.from({ length: n }, (_, i) => last - n + 1 + i).map((m) => `${Math.floor(m / 12)}-${`${(m % 12) + 1}`.padStart(2, "0")}`);
}
function realDay(date: string): string {
  const d = new Date(`${date}T00:00:00Z`);
  if (Number.isNaN(d.getTime()) || d.toISOString().slice(0, 10) !== date) throw `"${date}" is not a date.`;
  return date;
}
const inMonth = (month: string) => {
  const from = realDay(`${month}-01`);
  return { from, to: plusDays(`${plusDays(from, 31).slice(0, 7)}-01`, -1) };
};

/** Rust answers errors as plain text, so these are strings too. */
function get<T extends { id: number }>(list: T[], id: number, what: string): T {
  const found = list.find((x) => x.id === id);
  if (!found) throw `There is no ${what} with the id ${id}.`;
  return found;
}
function positive(amount: number) {
  if (!(amount > 0)) throw "The amount must be more than 0.";
}

/** "NETFLIX 0312" = "netflix". A name of digits only stays. */
const shopOf = (name: string) =>
  name.toLowerCase().replace(/\d+([-./:]\d+)*|[*#]/g, " ").replace(/\s+/g, " ").trim() || name.trim().toLowerCase();
const named = (name: string, text: string) => {
  const t = text.trim().toLowerCase();
  return name.toLowerCase().includes(t) || shopOf(name).includes(t);
};

// ── State ────────────────────────────────────────────────────────────────────

let state: State;
let changes: (Change & { before: State })[];
let changeId: number;

/** "empty": a first start. */
export function reset(empty = false): void {
  changes = [];
  changeId = 0;
  const categories = categoriesFile.answer.categories.map(({ id, name, type }) => ({ id, name, type }) as State["categories"][number]);
  state = {
    nextId: 1000, rows: [], accounts: [], statements: [], matches: [], answered: [], deleted: [], budgets: [], goals: [], categories, rules: [],
    rates: [], subscriptions: [], gaps: [], layouts: [], currency: null, monthlyIncome: null,
  };
  if (empty) return;

  state.rows = (transactionsFile.answer.rows as Tx[]).map(({ shop: _s, currency: _c, kind: _k, account: _a, statement, transfer, ...r }) => ({
    ...r, statements: statement ? [statement] : [], pair: transfer ? Math.min(r.id, transfer.otherId) : null, afterAnchor: false,
  }));
  state.accounts = (accountsFile.answer.accounts as Account[]).map(({ id, name, type, currency, closed, question, balance, balanceDate }) => {
    const since = state.rows.filter((r) => r.accountId === id && r.date > (balanceDate ?? ""));
    const anchor = balanceDate ? { date: balanceDate, amount: round(balance - total(since.map(signed))), typedToday: false } : null;
    return { id, name, type, currency, closed, question, anchor };
  });
  const held = statementFile.answer as Statement;
  state.statements = (statementsFile.answer.statements as StatementInfo[]).map(({ account: _a, currency: _c, rowCount: _r, ...s }) => {
    if (s.id === held.id) return { ...s, opening: held.opening, closing: held.closing, notes: held.notes, rows: held.rows };
    const rows = state.rows.flatMap((r) => r.statements.filter((x) => x.id === s.id).map((x) => {
      const printed = { date: r.date, description: r.name, amount: r.amount, direction: r.direction };
      return { ...printed, id: 2000 + r.id, page: x.page, line: x.line, added: false, ignored: false, changed: false, balance: null, printed };
    })).sort((a, b) => a.line - b.line);
    const a = get(state.accounts, s.accountId, "account");
    // The file that raised the question says something else than the typed balance.
    const off = a.question?.statementId === s.id ? (a.question.typed ?? 0) - a.question.statement : 0;
    const at = (day: string) => (s.status === "verified" ? round(balanceOn(a, day) - off) : null);
    return { ...s, rows, opening: at(plusDays(s.start, -1)), closing: at(s.end) };
  });
  state.matches = (reviewsFile.answer.matches as Match[]).map((m) => ({ ...m, first: m.first.id, second: m.second.id }));
  state.budgets = budgetsFile.answer.budgets.map(({ id, category, currency, limit }) => ({ id, category, currency, limit }));
  state.goals = (goalsFile.answer.goals as Goal[]).map(({ id, name, kind, accountId, target, targetDate }) => ({ id, name, kind, accountId, target, targetDate }));
  state.rules = rulesFile.answer.rules.map(({ id, contains, category }) => ({ id, contains, category }));
  state.rates = accountsFile.answer.rates;
  state.subscriptions = subscriptionsFile.answer.subscriptions;
  state.gaps = accountsFile.answer.quality.gaps;
  state.layouts = [1];
  ({ currency: state.currency, monthlyIncome: state.monthlyIncome } = settingsFile.answer);
  // Never change the imported files themselves.
  state = structuredClone(state);
}

const account = (id: number) => get(state.accounts, id, "account");
const mainCurrency = () => state.currency ?? state.accounts[0]?.currency ?? "USD";
const currencies = () => [...new Set([mainCurrency(), ...state.accounts.map((a) => a.currency)])];

const isDeposit = (accountId: number) => account(accountId).type === "investment";

/** A deposit or investment takes no payments: whatever would put one there is refused. */
function takesPayments(a: StoredAccount) {
  if (a.type === "investment") throw `${a.name} only has a balance. Type a new one instead.`;
}
/** The last balance typed for that day or earlier: its day and amount. */
const typedOn = (a: StoredAccount, day: string) => Object.entries(a.typed ?? {}).filter(([d]) => d <= day).sort().at(-1);

// ── Rows ─────────────────────────────────────────────────────────────────────

/** What a row counts as (06 section 5.1). */
function kindOf(r: Row): Tx["kind"] {
  if (r.pair || r.excluded === "transfer") return "transfer";
  if (r.direction === "out") return "expense";
  const type = state.categories.find((c) => c.name === r.category)?.type;
  if (account(r.accountId).type !== "credit") return type === "expense" ? "refund" : "income";
  // A bill payment stays one unless the user chose the category.
  if (/payment|autopay/i.test(r.name) && !(r.categoryBy === "user" && type)) return "payment";
  return type === "income" ? "income" : "refund";
}

function otherSide(r: Row): Row | undefined {
  return r.pair ? state.rows.find((x) => x.pair === r.pair && x !== r) : undefined;
}

function toTx(r: Row): Tx {
  const { statements, pair: _pair, afterAnchor: _after, ...rest } = r;
  const { name, currency } = account(r.accountId);
  const other = otherSide(r);
  const there = other && account(other.accountId);
  return {
    ...rest, shop: shopOf(r.name), currency, kind: kindOf(r), account: name,
    ...(statements.length && { statement: statements[0] }),
    ...(there && { transfer: { otherId: other.id, otherAccount: there.name, otherAmount: other.amount, otherCurrency: there.currency } }),
  };
}

const isIncome = (t: Tx) => !t.excluded && t.kind === "income";
const isSpending = (t: Tx) => !t.excluded && (t.kind === "expense" || t.kind === "refund");

/** Without the rows of a deposit or investment: month numbers and shops don't see them. */
const offDeposits = (list: Tx[]) => list.filter((t) => !isDeposit(t.accountId));

/** All rows of a filter, newest first. Every total below is made from this. */
function find(f: TxFilter): Tx[] {
  const text = f.text?.trim().toLowerCase();
  if (f.from) realDay(f.from);
  if (f.to) realDay(f.to);
  return state.rows
    .filter((r) => f.statementId === undefined || r.statements.some((s) => s.id === f.statementId))
    .map(toTx)
    .filter((t) =>
      (!text || named(t.name, text) || t.note.toLowerCase().includes(text) || Number(text) === t.amount) &&
      (!f.from || t.date >= f.from) &&
      (!f.to || t.date <= f.to) &&
      (!f.accountIds || f.accountIds.includes(t.accountId)) &&
      (!f.categories || f.categories.includes(t.category)) &&
      (!f.kind || (f.kind === "transfer" ? t.kind === "transfer" : t.kind !== "transfer" && t.direction === f.kind)) &&
      (f.min === undefined || t.amount >= f.min) &&
      (f.max === undefined || t.amount <= f.max) &&
      (f.excluded === undefined || !!t.excluded === f.excluded) &&
      (!f.currency || t.currency === f.currency) &&
      (!f.counts || (f.counts !== "spending" && isIncome(t)) || (f.counts !== "income" && isSpending(t))))
    .sort(newest);
}

function sums(list: Tx[]): Sum[] {
  const of = (currency: string, direction: string) => total(list.filter((t) => t.currency === currency && t.direction === direction).map((t) => t.amount));
  return currencies().filter((c) => list.some((t) => t.currency === c)).map((currency) => ({ currency, in: of(currency, "in"), out: of(currency, "out") }));
}

const income = (f: TxFilter) => total(find({ ...f, counts: "income" }).map(signed));
const spent = (f: TxFilter) => total(find({ ...f, counts: "spending" }).map((t) => -signed(t))) || 0; // never -0

// ── Queries ──────────────────────────────────────────────────────────────────

/** A deposit's transfers after the typed day `typed` (all without one), up to `day`. */
const transfersAfter = (id: number, typed: string, day: string) => state.rows.filter((r) => r.accountId === id && r.date > typed && r.date <= day);

function balanceOn(a: StoredAccount, day: string): number {
  if (a.type === "investment") {
    const [date, amount] = typedOn(a, day) ?? [];
    return date === undefined ? 0 : round(amount! + total(transfersAfter(a.id, date, day).map(signed)));
  }
  const mine = state.rows.filter((r) => r.accountId === a.id);
  const { date, amount } = a.anchor ?? { date: "", amount: 0 };
  if (day < date) return round(amount - total(mine.filter((r) => r.date > day && r.date <= date && !r.afterAnchor).map(signed)));
  const since = mine.filter((r) => (r.date > date && r.date <= day) || (r.date === date && r.afterAnchor));
  return round(amount + total(since.map(signed)));
}

/** The end of the last statement that counts, or the last payment. */
function dataUntil(a: StoredAccount): string | null {
  const days = [
    ...state.rows.filter((r) => r.accountId === a.id && r.date <= TODAY).map((r) => r.date),
    ...state.statements.filter((s) => s.accountId === a.id && s.status !== "held").map((s) => s.end),
  ];
  return days.sort().at(-1) ?? null;
}

const inUse = (id: number) => [...state.rows, ...state.statements, ...state.goals].some((x) => x.accountId === id);

function typedOnly(a: StoredAccount, day: string) {
  const [date = null] = typedOn(a, day) ?? [];
  const after = transfersAfter(a.id, date ?? "", day);
  const asOf = date && (after.map((r) => r.date).sort().at(-1) ?? date);
  // A closed one that holds 0 is paid out, however long ago.
  return { balanceDate: date, asOf, transfers: after.length, balanceOld: !!date && date < plusDays(day, -35) && !(a.closed && balanceOn(a, day) === 0) };
}

function accountTotals(day = TODAY) {
  realDay(day);
  const accounts = [...state.accounts].sort((a, b) => Number(a.closed) - Number(b.closed)).map((a): Account => {
    const last = state.statements.filter((s) => s.accountId === a.id && s.status !== "held").sort((x, y) => y.end.localeCompare(x.end))[0];
    return {
      id: a.id, name: a.name, type: a.type, currency: a.currency, balance: balanceOn(a, day),
      balanceDate: a.anchor?.date ?? null, asOf: dataUntil(a), closed: a.closed,
      inUse: inUse(a.id),
      lastStatement: last ? { id: last.id, file: last.file, end: last.end } : null,
      importDue: !a.closed && !!last && last.end < plusDays(TODAY, -35),
      question: a.question,
      ...(a.type === "investment" && typedOnly(a, day)),
    };
  });
  const totals: Money[] = currencies()
    .filter((c) => accounts.some((a) => a.currency === c))
    .map((currency) => ({ currency, amount: total(accounts.filter((a) => a.currency === currency).map((a) => a.balance)) }));
  const main = mainCurrency();
  const converted = totals.map((t) => (t.currency === main ? t.amount : t.amount * (state.rates.find((r) => r.from === t.currency)?.rate ?? NaN)));
  const combined = totals.length > 1 && !converted.some(Number.isNaN) ? { currency: main, amount: round(total(converted), main) } : null;
  return { accounts, totals, combined, rates: state.rates };
}

function quality(currency?: string): Quality {
  const mine = (accountId: number) => !currency || account(accountId).currency === currency;
  const statements = state.statements.filter((s) => mine(s.accountId));
  return {
    matchesWaiting: state.matches.filter((m) => [m.first, m.second].some((id) => mine(get(state.rows, id, "payment").accountId))).length,
    heldStatements: statements.filter((s) => s.status === "held").length,
    uncheckedStatements: statements.filter((s) => ["unverified", "accepted"].includes(s.status) && !s.checked).length,
    gaps: state.gaps.filter((g) => mine(g.accountId)),
  };
}

function budgetsOf(month: string): Budget[] {
  return state.budgets.map((b) => {
    const used = spent({ ...inMonth(month), currency: b.currency, categories: [b.category] });
    return { ...b, spent: used, left: round(b.limit - used) };
  });
}

function leftToSpend(month: string, currency: string): LeftToSpend | null {
  if (month !== TODAY.slice(0, 7) || currency !== mainCurrency()) return null;
  if (state.monthlyIncome === null) return { state: "no_income" };
  const old = (a: StoredAccount) => !a.closed && ["checking", "credit"].includes(a.type) && (dataUntil(a) ?? "") < plusDays(TODAY, -7);
  if (state.accounts.some(old)) return { state: "old_data" };
  const budgets = budgetsOf(month).filter((b) => b.currency === currency);
  const due = state.subscriptions.filter((s) =>
    s.currency === currency && s.nextDate.startsWith(month) && !s.lastDate.startsWith(month) && !budgets.some((b) => b.category === s.category));
  const parts = {
    income: state.monthlyIncome,
    spent: spent({ ...inMonth(month), currency }),
    budgets: total(budgets.map((b) => Math.max(0, b.left))),
    subscriptions: total(due.map((s) => s.amount)),
  };
  return { state: "ok", amount: round(parts.income - parts.spent - parts.budgets - parts.subscriptions), ...parts };
}

function overview({ month = TODAY.slice(0, 7), currency = mainCurrency() }: { month?: string; currency?: string }): Overview {
  const thisMonth = TODAY.slice(0, 7);
  const shown = { ...inMonth(month), currency };
  const withData = [...new Set(offDeposits(find({ currency })).map((t) => t.date.slice(0, 7)))];
  const byCategory = [...group(find({ ...shown, counts: "spending" }), (t) => t.category ?? "").values()]
    .map((list) => ({ category: list[0].category, amount: total(list.map((t) => -signed(t))) }))
    .sort((a, b) => b.amount - a.amount);
  const rest = byCategory.slice(5);
  const subscriptions = state.subscriptions.filter((s) => s.currency === currency).sort((a, b) => a.nextDate.localeCompare(b.nextDate));
  const inChart = (m: string) => ({ month: m, income: income({ ...inMonth(m), currency }), spent: spent({ ...inMonth(m), currency }) });
  // As in Rust: see overview.rs.
  const newest = withData.filter((m) => m <= thisMonth).sort().at(-1);
  const end = newest && newest < monthsUpTo(thisMonth, 3)[0] ? newest : thisMonth;
  const six = month > thisMonth
    ? monthsUpTo(thisMonth, 6, Math.ceil((monthNumber(month) - monthNumber(thisMonth)) / 6) * 6)
    : monthsUpTo(end, 6, -Math.floor(Math.max(0, monthNumber(end) - monthNumber(month)) / 6) * 6);
  const before = monthsUpTo(month, 2)[0];
  return {
    month, thisMonth, months: [...new Set([thisMonth, ...withData])].sort().reverse(), latestMonth: withData[0] ?? null,
    // A currency that only balances are typed in has no month to show; the main one stays.
    currency, currencies: currencies().filter((c) => c === mainCurrency() || state.accounts.some((a) => a.currency === c && a.type !== "investment")),
    count: offDeposits(find(shown)).length,
    spent: spent(shown), income: income(shown), net: round(income(shown) - spent(shown)),
    leftToSpend: leftToSpend(month, currency),
    byMonth: six.map(inChart),
    before: withData.some((m) => m <= before) ? inChart(before) : null,
    categories: byCategory.slice(0, 5),
    others: rest.length ? { categories: rest.map((c) => c.category), amount: total(rest.map((c) => c.amount)) } : null,
    budgets: budgetsOf(month).filter((b) => b.currency === currency).sort((a, b) => b.spent / b.limit - a.spent / a.limit).slice(0, 4),
    subscriptions, subscriptionsTotal: total(subscriptions.map((s) => s.amount)),
    ...accountTotals(),
    uncategorized: find({ categories: [null], counts: "both" }).length,
    quality: quality(currency),
  };
}

function goal(g: State["goals"][number]): Goal {
  const a = state.accounts.find((x) => x.id === g.accountId);
  const currency = a?.currency ?? mainCurrency();
  const problem = !a ? "no_account" : state.goals.some((x) => x.accountId === g.accountId && x.id < g.id) ? "not_counted" : null;
  // How far it is can't be said from a balance that nobody knows: no number at all.
  const known = !!a && (a.type === "investment" ? !!typedOn(a, TODAY) : !!a.anchor);
  const balance = a && !problem && known ? balanceOn(a, TODAY) : null;
  const owed = Math.max(0, -(balance ?? 0));
  const [reached, rest] = problem ? [0, g.target]
    : balance === null ? [null, null]
    : g.kind === "debt" ? [Math.max(0, round(g.target - owed)), owed]
    : [Math.max(0, balance), Math.max(0, round(g.target - balance))];
  // Whole months from today; in the last one everything is needed.
  const months = g.targetDate
    ? (Number(g.targetDate.slice(0, 4)) - Number(TODAY.slice(0, 4))) * 12 + Number(g.targetDate.slice(5, 7)) - Number(TODAY.slice(5, 7)) -
      (g.targetDate.slice(8) < TODAY.slice(8) ? 1 : 0)
    : 0;
  return {
    id: g.id, name: g.name, kind: g.kind, accountId: g.accountId, account: a?.name ?? null, currency,
    target: g.target, reached, rest, targetDate: g.targetDate,
    monthly: !problem && rest && g.targetDate && g.targetDate > TODAY ? round(rest / Math.max(1, months), currency) : null,
    problem,
  };
}

function shops(): Shop[] {
  const size = (s: Shop) => Math.max(...s.sums.map((x) => x.in + x.out));
  return [...group(find({ categories: [null], counts: "both" }), (t) => shopOf(t.name))]
    .map(([shop, list]) => ({ shop, name: list[0].name, count: list.length, sums: sums(list) }))
    .sort((a, b) => size(b) - size(a));
}

/** The same walk as `statement::check`. */
function check(s: Pick<StoredStatement, "opening" | "closing" | "rows" | "scan">): { check: Statement["check"]; break: Break | null } {
  // A scan's balances beside the payments are read, not confirmed: only its ends count.
  const rows = s.rows.filter((r) => !r.ignored).map((r) => (s.scan ? { ...r, balance: null } : r));
  const unknown = rows.findIndex((r) => r.direction === null);
  if (unknown >= 0) return { check: "held", break: { row: unknown, rowId: rows[unknown].id, line: rows[unknown].line, expected: null, printed: null } };
  if (s.opening === null || (s.closing === null && !rows.some((r) => r.balance !== null))) return { check: "unverified", break: null };
  let running = s.opening;
  for (const [row, r] of rows.entries()) {
    running = round(running + signed(r));
    if (r.balance !== null && r.balance !== running)
      return { check: "held", break: { row, rowId: r.id, line: r.line, expected: running, printed: r.balance } };
  }
  return s.closing === null || s.closing === running
    ? { check: "verified", break: null }
    : { check: "held", break: { row: null, rowId: null, line: null, expected: running, printed: s.closing } };
}

function statementInfo(s: StoredStatement): StatementInfo {
  const { name, currency } = account(s.accountId);
  const { id, file, accountId, start, end, status, checked } = s;
  return { id, file, accountId, account: name, currency, start, end, status, checked, ...(s.scan && { scan: true as const }), rowCount: s.rows.filter((r) => !r.ignored).length };
}

/** Also in another file, or typed by hand: stays when the statement goes. */
const stays = (r: Row) => r.statements.length > 1 || r.source === "manual";

function statement(id: number): Statement {
  const s = get(state.statements, id, "statement");
  const mine = state.rows.filter((r) => r.statements.some((x) => x.id === id));
  const gone = mine.filter((r) => !stays(r));
  // Statements from the fixtures have no printed balances, so what was found then still holds.
  const result = s.status === "held" ? check(s) : { check: s.status === "accepted" ? ("held" as const) : s.status, break: null };
  return {
    ...statementInfo(s), ...result, ...(s.scan && { openingOk: s.openingOk, closingOk: s.closingOk }), opening: s.opening, closing: s.closing, notes: s.notes ?? [], rows: s.rows,
    removal: s.status === "held" ? null : { removed: gone.length, edited: gone.filter((r) => r.edited).length, stay: mine.length - gone.length },
  };
}

const queries: { [K in keyof FinanceQueries]: (args: FinanceQueries[K]["args"]) => FinanceQueries[K]["answer"] } = {
  transactions({ filter, offset, limit }) {
    const found = find(filter);
    return { rows: found.slice(offset, offset + limit), total: found.length, sums: sums(found), quality: quality() };
  },
  overview,
  accounts: ({ on }) => ({ ...accountTotals(on), quality: quality() }),
  budgets({ month }) {
    const currency = mainCurrency();
    const months = monthsUpTo(TODAY, 4).slice(0, 3);
    const full = months.every((m) => offDeposits(find({ ...inMonth(m), currency })).length);
    const free = state.categories.filter((c) => c.type === "expense" && !state.budgets.some((b) => b.category === c.name && b.currency === currency));
    const suggestions = free
      .map((c) => ({ category: c.name, currency, amount: round(total(months.map((m) => spent({ ...inMonth(m), currency, categories: [c.name] }))) / 3, currency) }))
      .filter((s) => full && s.amount > 0);
    return { budgets: budgetsOf(month), suggestions, quality: quality() };
  },
  goals: () => ({ goals: state.goals.map(goal) }),
  categories: () => ({
    categories: state.categories.map((c) => ({
      ...c,
      count: state.rows.filter((r) => r.category === c.name).length,
      budgets: state.budgets.filter((b) => b.category === c.name).length,
      rules: state.rules.filter((r) => r.category === c.name).length,
    })),
  }),
  rules: () => ({
    rules: state.rules.map((r) => ({ ...r, count: state.rows.filter((t) => !isDeposit(t.accountId) && named(t.name, r.contains)).length })),
    shops: shops(),
  }),
  subscriptions: () => ({
    subscriptions: state.subscriptions,
    totals: [...group(state.subscriptions, (s) => s.currency)].map(([currency, list]) => ({ currency, amount: total(list.map((s) => s.amount)) })),
  }),
  statements: () => ({
    statements: state.statements
      .map(statementInfo)
      .sort((a, b) => Number(b.status === "held") - Number(a.status === "held") || b.end.localeCompare(a.end) || b.id - a.id),
  }),
  statement: ({ id }) => statement(id),
  // A page with a grey line where each payment is.
  scan_page: () => scanPageFile.answer,
  reviews: () => ({
    matches: state.matches.map((m) => {
      const first = get(state.rows, m.first, "payment");
      const other = isTyped(m) && otherSide(first);
      return { ...m, first: toTx(first), second: toTx(get(state.rows, m.second, "payment")), ...(other && { otherTyped: !other.statements.length }) };
    }),
    quality: quality(),
  }),
  changes: () => ({ changes: changes.slice(0, 50).map(({ before: _before, ...c }) => c) }),
  money_settings: () => ({ currency: state.currency, monthlyIncome: state.monthlyIncome }),
};

export async function financeQuery<K extends keyof FinanceQueries>(name: K, args: FinanceQueries[K]["args"]): Promise<FinanceQueries[K]["answer"]> {
  if (!queries[name]) throw `unknown query: ${name}`;
  return structuredClone(queries[name](args));
}

// ── Actions ──────────────────────────────────────────────────────────────────

/** The longest text wins; of equal length, the older rule. */
function ruleFor(name: string, rules = state.rules) {
  return rules.filter((r) => named(name, r.contains)).sort((a, b) => b.contains.length - a.contains.length || a.id - b.id)[0];
}

/** Rows this rule changes, or would change: never one the user has categorized. */
function older(rule: State["rules"][number]): Row[] {
  const rules = [...state.rules.filter((r) => r.id !== rule.id), rule];
  return state.rows.filter((r) =>
    r.category !== rule.category && r.categoryBy !== "user" && !["transfer", "payment"].includes(kindOf(r)) && ruleFor(r.name, rules) === rule);
}

function checkCategory(name: string) {
  if (!state.categories.some((c) => c.name === name)) throw `There is no category "${name}".`;
}

function categorize(r: Row, category: string | null | undefined) {
  if (category) {
    checkCategory(category);
    Object.assign(r, { category, categoryBy: "user" });
  } else {
    const rule = category === null ? undefined : ruleFor(r.name);
    Object.assign(r, { category: rule?.category ?? null, categoryBy: rule ? "rule" : null });
  }
}

function addRow(f: TxFields, more: Partial<Row> = {}): Row {
  positive(f.amount);
  realDay(f.date);
  const { anchor } = account(f.accountId);
  const row: Row = {
    id: state.nextId++, date: f.date, name: f.name, note: f.note ?? "", amount: f.amount, direction: f.direction, accountId: f.accountId,
    category: null, categoryBy: null, excluded: null, edited: false, source: "manual", statements: [], pair: null,
    afterAnchor: !!anchor?.typedToday && anchor.date === f.date, ...more,
  };
  state.rows.push(row);
  return row;
}

/** The one way a transfer comes apart. A deposit takes no payments, so its row goes with the
 * transfer. Answers the account whose row went. */
function unlink(pair: number): { id: number; name: string } | undefined {
  const sides = state.rows.filter((r) => r.pair === pair);
  for (const r of sides) r.pair = null;
  const gone = sides.find((r) => isDeposit(r.accountId));
  if (!gone) return;
  removeRows(new Set([gone.id]));
  const { id, name } = account(gone.accountId);
  return { id, name };
}

function removeRows(ids: Set<number>) {
  for (const r of state.rows.filter((r) => ids.has(r.id))) if (r.pair) unlink(r.pair);
  state.rows = state.rows.filter((r) => !ids.has(r.id));
  state.matches = state.matches.filter((m) => !ids.has(m.first) && !ids.has(m.second));
}

function pairUp(a: Row, b: Row) {
  if (a.pair || b.pair) throw "This payment is already part of a transfer.";
  if (a.accountId === b.accountId || a.direction === b.direction) throw "A transfer needs money out of one account and into another.";
  if (account(a.accountId).currency === account(b.accountId).currency && a.amount !== b.amount) throw "Both sides must have the same amount.";
  a.pair = b.pair = state.nextId++;
  a.excluded = b.excluded = null;
  // As in Rust, "the same payment?" stays open: a transfer can be in the list twice.
  state.matches = state.matches.filter((m) => m.kind === "same" || ![a.id, b.id].some((id) => id === m.first || id === m.second));
}

function renameCategory(from: string, to: string | null) {
  for (const r of state.rows) if (r.category === from) Object.assign(r, { category: to, categoryBy: to && r.categoryBy });
  if (to) for (const r of state.rules) if (r.category === from) r.category = to;
  state.rules = state.rules.filter((r) => r.category !== from);
}

// ── Typed payments that a checked statement doesn't have ─────────────────────

const TWIN_DAYS = 10;
const LATE_DAYS = 4;
const isTyped = (m: State["matches"][number]) => m.reason === "statement" || m.reason === "missing";
const daysApart = (a: string, b: string) => Math.abs(Date.parse(a) - Date.parse(b)) / 86_400_000;
const words = (name: string) =>
  shopOf(name).split(/[^\p{L}\p{N}]+/u).filter((w) => w.length > 2 && /\p{L}/u.test(w) && !["the", "and", "for", "pos", "card", "debit", "direct", "payment", "transfer"].includes(w));

/** Equal balances say that nothing happened between them, unless both are 0 (a card that is paid off). */
const nothingBetween = (before: number | null, after: number | null) => before !== null && before !== 0 && before === after;

/** The days that the checked statements of an account list completely. */
function covered(a: StoredAccount): { from: string; to: string }[] {
  const out: { from: string; to: string; closing: number | null }[] = [];
  const typed = a.anchor && !a.anchor.fromStatement ? a.anchor : null;
  const checked = state.statements.filter((s) => s.accountId === a.id && s.status === "verified").sort((x, y) => x.start.localeCompare(y.start) || x.end.localeCompare(y.end));
  for (const s of checked) {
    const run = out.at(-1);
    if (run && (s.start <= plusDays(run.to, 1) || (nothingBetween(run.closing, s.opening)))) {
      if (s.end > run.to) Object.assign(run, { to: s.end, closing: s.closing });
    } else {
      const from = typed && typed.date < s.start && nothingBetween(typed.amount, s.opening) ? plusDays(typed.date, 1) : plusDays(s.start, 1);
      out.push({ from, to: s.end, closing: s.closing });
    }
  }
  return out;
}

/** What to ask about one account: `[typed, row]`, or `[typed, typed]` if no row can be it. */
function unlisted(a: StoredAccount): [number, number][] {
  const days = covered(a);
  const open = new Set(state.matches.filter((m) => !isTyped(m)).flatMap((m) => [m.first, m.second]));
  const mine = state.rows.filter((r) => r.accountId === a.id);
  const ofFile = (r: Row) => r.statements.some((x) => state.statements.some((s) => s.id === x.id && s.accountId === a.id));
  const gone = state.deleted.filter((r) => r.accountId === a.id && ofFile(r));
  const rows = [...mine.filter((r) => r.source === "import" && ofFile(r)), ...gone];
  const typed = mine.filter((r) => r.source === "manual" && !r.statements.length && !state.answered.includes(r.id) && !open.has(r.id));
  const inside = typed.flatMap((t) => {
    const ends = days.filter((d) => t.date >= d.from && t.date <= d.to).map((d) => d.to);
    return ends.length ? [{ t, end: ends.sort().at(-1)! }] : [];
  });
  const twins: { key: (number | boolean)[]; t: number; r: number }[] = [];
  const unsure = new Set<number>();
  for (const { t } of inside) {
    for (const r of rows) {
      const apart = Math.round(Math.abs(t.amount - r.amount) * 1000);
      if (r.direction !== t.direction || daysApart(t.date, r.date) > TWIN_DAYS || apart * 20 > Math.round(r.amount * 1000)) continue;
      if (open.has(r.id) || gone.includes(r)) unsure.add(t.id);
      else twins.push({ key: [!words(t.name).some((w) => words(r.name).includes(w)), apart, daysApart(t.date, r.date), t.id, r.id], t: t.id, r: r.id });
    }
  }
  twins.sort((x, y) => x.key.map((v, i) => Number(v) - Number(y.key[i])).find((d) => d) ?? 0);
  const asked = new Set<number>(), used = new Set<number>();
  const out: [number, number][] = [];
  for (const { t, r } of twins) {
    if (asked.has(t) || used.has(r)) continue;
    asked.add(t);
    used.add(r);
    out.push([t, r]);
  }
  for (const { t, end } of inside) if (!asked.has(t.id) && !unsure.has(t.id) && t.date <= plusDays(end, -LATE_DAYS)) out.push([t.id, t.id]);
  return out;
}

/** Redoes the questions about typed payments. One that still holds keeps its id. Answers how many are new. */
function askTyped(): number {
  const wanted = state.accounts.flatMap(unlisted).map(([first, second]) => ({ first, second, reason: first === second ? "missing" as const : "statement" as const }));
  const same = (a: (typeof wanted)[number], b: State["matches"][number]) => a.first === b.first && a.second === b.second && a.reason === b.reason;
  state.matches = state.matches.filter((m) => !isTyped(m) || wanted.some((w) => same(w, m)));
  const fresh = wanted.filter((w) => !state.matches.some((m) => same(w, m)));
  for (const w of fresh) state.matches.push({ id: state.nextId++, kind: "same", ...w });
  return fresh.length;
}

/** Puts a statement's rows into the ledger. `afterBalance`: lines the user says came after the typed balance. */
function file(s: StoredStatement, status: StoredStatement["status"], afterBalance: number[] = []): Omit<Imported, "change"> {
  s.status = status;
  const a = account(s.accountId);
  if (!a.anchor && status === "verified") a.anchor = { date: plusDays(s.start, -1), amount: s.opening!, typedToday: false, fromStatement: true };
  const before = state.rows.filter((r) => r.accountId === a.id);
  const near = (r: Row, date: string) => r.date >= plusDays(date, -3) && r.date <= plusDays(date, 3);
  const out = { statementId: s.id, status, added: 0, alreadyThere: 0, categorized: 0, toReview: 0, sameEndAs: s.file.includes("twin") ? "june.pdf" : null };
  for (const p of s.rows.filter((r) => !r.ignored)) {
    const ref = { id: s.id, file: s.file, page: p.page, line: p.line, text: p.added ? "" : `${p.printed.date} ${p.printed.description} ${signed(p.printed).toFixed(2)}` };
    const like = before.filter((r) => r.amount === p.amount && r.direction === p.direction && !r.statements.some((x) => x.id === s.id));
    const same = like.find((r) => r.date === p.date && r.name === p.description);
    if (same) {
      same.statements.push(ref);
      out.alreadyThere++;
      continue;
    }
    const row = addRow(
      { accountId: a.id, direction: p.direction!, name: p.description, amount: p.amount, date: p.date },
      { source: "import", statements: [ref], afterAnchor: afterBalance.includes(p.line) },
    );
    categorize(row, undefined);
    out.added++;
    if (row.category) out.categorized++;
    const twin = like.find((r) => near(r, p.date));
    if (twin) {
      state.matches.push({ id: state.nextId++, kind: "same", reason: "near", first: twin.id, second: row.id });
      out.toReview++;
    }
  }
  out.toReview += askTyped();
  return out;
}

function heldStatement(id: number): StoredStatement {
  const s = get(state.statements, id, "statement");
  if (s.status !== "held") throw "This statement is already in your payments.";
  return s;
}

function waiting(ids: number[]) {
  const found = state.matches.filter((m) => ids.includes(m.id));
  if (!found.length) throw "This was already decided.";
  state.matches = state.matches.filter((m) => !ids.includes(m.id));
  return found;
}

/** The other sides of two transfers: they must be able to be one payment, or one side would count again. */
function checkTransfers(a: Row, b: Row) {
  const [x, y] = [account(a.accountId), account(b.accountId)];
  const why = x.id !== y.id ? `One of these payments is a transfer with ${x.name}, the other with ${y.name}.`
    : !isDeposit(x.id) && a.statements.length && b.statements.length ? `Each of these payments is a transfer with its own statement line in ${x.name}.`
    : null;
  if (why) throw `${why} Open one of them in Transactions and choose "Not a transfer", then answer again.`;
}

/** A payment in a message: its name, day and amount. */
function called(r: Row) {
  const month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][Number(r.date.slice(5, 7)) - 1];
  const amount = r.amount.toFixed(decimals(account(r.accountId).currency));
  return `${r.name ? `${r.name}, ` : ""}${Number(r.date.slice(8))} ${month}, ${amount}`;
}

/**
 * Two entries are one payment: `first` stays. `asked`: the user said so, so on top of a typed
 * balance it is what either of them was. A row here doesn't keep when it was typed: only its mark
 * says that it came after the balance, so a payment typed after it for an earlier day and then
 * moved to its day is not counted, as it is in the app.
 */
function merge(first: Row, second: Row, asked: boolean) {
  // What the user typed comes first; the other one fills what is missing.
  const [a, b] = second.source === "manual" ? [second, first] : [first, second];
  const { category, categoryBy } = a.category ? a : b;
  const { anchor } = account(first.accountId);
  if (asked && anchor && !anchor.fromStatement && first.date <= anchor.date) {
    const counted = [first, second].some((r) => r.accountId === first.accountId && (r.date > anchor.date || (r.date === anchor.date && r.afterAnchor)));
    Object.assign(first, { date: counted ? anchor.date : first.date, afterAnchor: counted });
  }
  Object.assign(first, { source: a.source, note: a.note || b.note, excluded: a.excluded ?? b.excluded, category, categoryBy });
  first.statements.push(...second.statements);
  // The transfer goes to the one that stays. If both have one, their other sides are one too.
  if (second.pair && !first.pair) {
    first.pair = second.pair;
    first.excluded = second.pair = null;
  } else if (second.pair) {
    const stays = otherSide(first)!, goes = otherSide(second)!;
    const copy = isDeposit(goes.accountId);
    unlink(second.pair);
    if (!copy) merge(stays, goes, asked);
  }
  removeRows(new Set([second.id]));
}

type Extra<K extends keyof FinanceActions> = K extends keyof FinanceAnswers ? FinanceAnswers[K] : void;

const actions: { [K in Exclude<keyof FinanceActions, "undo">]: (args: FinanceActions[K]) => Extra<K> } = {
  add_transaction(f) {
    takesPayments(account(f.accountId));
    const row = addRow(f);
    categorize(row, f.category ?? undefined);
    const { anchor } = account(f.accountId);
    return { id: row.id, beforeBalance: !!anchor && f.date <= anchor.date && !row.afterAnchor };
  },
  update_transaction({ id, set }) {
    const r = get(state.rows, id, "payment");
    const { category, ...fields } = set;
    if (r.pair && (fields.amount ?? r.amount) !== r.amount) throw "Unlink the transfer first.";
    if (r.pair && ((fields.accountId ?? r.accountId) !== r.accountId || (fields.direction ?? r.direction) !== r.direction)) throw "Unlink the transfer first.";
    if (fields.amount !== undefined) positive(fields.amount);
    if (fields.date !== undefined) realDay(fields.date);
    if (fields.accountId !== undefined && fields.accountId !== r.accountId) takesPayments(account(fields.accountId));
    if (account(fields.accountId ?? r.accountId).currency !== account(r.accountId).currency) throw "That account has another currency.";
    Object.assign(r, fields);
    if (Object.keys(fields).length) r.edited = true;
    if (category !== undefined) categorize(r, category);
    return { count: 1 };
  },
  delete_transactions({ ids }) {
    const rows = state.rows.filter((r) => ids.includes(r.id));
    const gone = new Set(rows.flatMap((r) => [r.id, otherSide(r)?.id ?? r.id]));
    state.deleted.push(...state.rows.filter((r) => gone.has(r.id) && r.statements.length));
    removeRows(gone);
    return { count: gone.size };
  },
  set_category({ ids, category }) {
    const rows = state.rows.filter((r) => ids.includes(r.id) && kindOf(r) !== "transfer");
    for (const r of rows) categorize(r, category);
    const shop = rows.length ? shopOf(rows[0].name) : "";
    const one = !!shop && rows.every((r) => shopOf(r.name) === shop);
    if (!category || !one || ruleFor(rows[0].name)?.category === category) return { count: rows.length, offer: null };
    const id = state.rules.find((r) => r.contains === shop)?.id ?? state.nextId;
    return { count: rows.length, offer: { shop, name: rows[0].name, more: older({ id, contains: shop, category }).length } };
  },
  set_excluded({ ids, value }) {
    const rows = state.rows.filter((r) => ids.includes(r.id) && !r.pair);
    for (const r of rows) r.excluded = value;
    return { count: rows.length };
  },
  link_transfer(a) {
    const r = get(state.rows, a.id, "payment");
    if ("outside" in a) {
      if (r.pair) throw "This payment is already part of a transfer.";
      r.excluded = "transfer";
    } else if ("otherId" in a) {
      pairUp(r, get(state.rows, a.otherId, "payment"));
    } else {
      const to = account(a.accountId);
      if (r.pair) throw "This payment is already part of a transfer.";
      if (to.type === "investment" && isDeposit(r.accountId)) throw "Type both balances.";
      const sameCurrency = account(a.accountId).currency === account(r.accountId).currency;
      if (!sameCurrency && !a.otherAmount) throw "The accounts have different currencies. How much arrived?";
      const direction = r.direction === "in" ? "out" : "in";
      // zanto's own name of one side is turned round for the other; any other name stays.
      const [here, there] = r.direction === "out" ? ["to", "from"] : ["from", "to"];
      const name = r.name === `Transfer ${here} ${account(a.accountId).name}` ? `Transfer ${there} ${account(r.accountId).name}` : r.name;
      pairUp(r, addRow({ accountId: a.accountId, direction, name, amount: sameCurrency ? r.amount : a.otherAmount!, date: r.date }));
      if (to.type === "investment") {
        const [date] = typedOn(to, TODAY) ?? [];
        const balance = date === undefined ? null : balanceOn(to, TODAY);
        return { deposit: { id: to.id, name: to.name, currency: to.currency, balance, coveredBy: date !== undefined && r.date <= date ? date : null } };
      }
    }
    return {};
  },
  unlink_transfer({ id }) {
    const r = get(state.rows, id, "payment");
    if (!r.pair && r.excluded !== "transfer") throw "This payment isn't a transfer.";
    r.excluded = null;
    const removedFrom = r.pair ? unlink(r.pair) : undefined;
    return removedFrom ? { removedFrom } : {};
  },
  save_account({ id, name, type, currency, balance }) {
    if (state.accounts.some((a) => a.name.toLowerCase() === name.toLowerCase() && a.id !== id)) throw `There is already an account "${name}".`;
    if (balance && realDay(balance.date) > TODAY) throw "The day of the balance can't be in the future.";
    let a: StoredAccount;
    if (id === undefined) {
      a = { id: state.nextId++, name, type, currency, closed: false, question: null, anchor: null };
      state.accounts.push(a);
    } else {
      a = account(id);
      if ((a.type === "investment") !== (type === "investment")) throw "The kind can't change to or from a deposit or investment.";
      if (a.currency !== currency && a.typed) throw "The currency can't change, because a balance is typed in it.";
      if (a.currency !== currency && inUse(id)) throw "The currency can't change, because this account is in use.";
      Object.assign(a, { name, type, currency });
    }
    if (balance && type === "investment") (a.typed ??= {})[balance.date] = balance.amount;
    else if (balance) {
      a.anchor = { ...balance, typedToday: balance.date === TODAY };
      a.question = null;
      for (const r of state.rows) if (r.accountId === a.id) r.afterAnchor = false;
    }
    return { id: a.id };
  },
  close_account: ({ id }) => {
    const a = account(id);
    a.closed = true;
    // A closed account still counts, so what is paid out must not stay in the total.
    if (a.type === "investment") (a.typed ??= {})[TODAY] = 0;
  },
  reopen_account: ({ id }) => void (account(id).closed = false),
  delete_account({ id }) {
    account(id);
    if (inUse(id)) throw "This account is in use. Close it instead.";
    state.accounts = state.accounts.filter((a) => a.id !== id);
  },
  use_statement_balance({ accountId }) {
    const a = account(accountId);
    if (!a.question) throw "There is no open question about this account.";
    a.anchor = { date: a.question.date, amount: a.question.statement, typedToday: false, fromStatement: true };
    a.question = null;
  },
  save_rate({ from, rate }) {
    if (from === mainCurrency()) throw `${from} is already the main currency.`;
    state.rates = state.rates.filter((r) => r.from !== from);
    if (rate === null) return;
    positive(rate);
    state.rates.push({ from, rate, date: TODAY });
  },
  save_budget({ category, currency, limit }) {
    checkCategory(category);
    positive(limit);
    const b = state.budgets.find((x) => x.category === category && x.currency === currency);
    if (b) b.limit = limit;
    else state.budgets.push({ id: state.nextId++, category, currency, limit });
  },
  delete_budget({ id }) {
    get(state.budgets, id, "budget");
    state.budgets = state.budgets.filter((b) => b.id !== id);
  },
  save_goal({ id, ...g }) {
    account(g.accountId);
    positive(g.target);
    if (g.targetDate) realDay(g.targetDate);
    if (state.goals.some((x) => x.accountId === g.accountId && x.id !== id)) throw "This account already has a goal.";
    if (id !== undefined) Object.assign(get(state.goals, id, "goal"), g);
    else state.goals.push({ id: (id = state.nextId++), ...g });
    return { id };
  },
  delete_goal({ id }) {
    get(state.goals, id, "goal");
    state.goals = state.goals.filter((g) => g.id !== id);
  },
  save_category(a) {
    const id = "id" in a ? a.id : undefined;
    if (state.categories.some((c) => c.name.toLowerCase() === a.name.toLowerCase() && c.id !== id)) throw `There is already a category "${a.name}".`;
    if ("type" in a) {
      state.categories.push({ id: state.nextId, name: a.name, type: a.type });
      return { id: state.nextId++ };
    }
    const c = get(state.categories, a.id, "category");
    for (const b of state.budgets) if (b.category === c.name) b.category = a.name;
    if (c.name !== a.name) renameCategory(c.name, a.name);
    c.name = a.name;
    return { id: a.id };
  },
  merge_category({ id, intoId }) {
    const [from, into] = [get(state.categories, id, "category"), get(state.categories, intoId, "category")];
    if (from === into || from.type !== into.type) throw "Only two categories of the same type can be merged.";
    renameCategory(from.name, into.name);
    state.budgets = state.budgets.filter((b) => b.category !== from.name);
    state.categories = state.categories.filter((c) => c !== from);
  },
  delete_category({ id }) {
    const c = get(state.categories, id, "category");
    renameCategory(c.name, null);
    state.budgets = state.budgets.filter((b) => b.category !== c.name);
    state.categories = state.categories.filter((x) => x !== c);
  },
  save_rule({ id, contains, category, alsoOlder }) {
    const text = contains.trim().toLowerCase();
    if (!text) throw "Type a part of the name.";
    checkCategory(category);
    const known = state.rules.find((r) => r.contains === text);
    if (known && id !== undefined && known.id !== id) throw `There is already a rule for "${text}".`;
    let rule = id !== undefined ? get(state.rules, id, "rule") : known;
    if (rule) Object.assign(rule, { contains: text, category });
    else state.rules.push((rule = { id: state.nextId++, contains: text, category }));
    const rows = older(rule);
    if (alsoOlder) for (const r of rows) Object.assign(r, { category, categoryBy: "rule" });
    return { id: rule.id, older: rows.length };
  },
  delete_rule({ id }) {
    get(state.rules, id, "rule");
    state.rules = state.rules.filter((r) => r.id !== id);
  },
  remove_statement({ id }) {
    const s = get(state.statements, id, "statement");
    if (s.status === "held") throw "This statement isn't in your payments yet.";
    const mine = state.rows.filter((r) => r.statements.some((x) => x.id === id));
    removeRows(new Set(mine.filter((r) => !stays(r)).map((r) => r.id)));
    for (const r of mine) r.statements = r.statements.filter((x) => x.id !== id);
    state.statements = state.statements.filter((x) => x !== s);
    const a = account(s.accountId);
    if (a.question?.statementId === id) a.question = null;
    if (a.anchor?.date === plusDays(s.start, -1) && a.anchor.amount === s.opening) {
      const next = state.statements.filter((x) => x.accountId === a.id && x.status === "verified").sort((x, y) => x.start.localeCompare(y.start))[0];
      a.anchor = next ? { date: plusDays(next.start, -1), amount: next.opening!, typedToday: false, fromStatement: true } : null;
    }
  },
  mark_checked: ({ id }) => void (get(state.statements, id, "statement").checked = true),
  dismiss({ kind, key }) {
    const asked = state.accounts.find((a) => a.question?.key === key);
    if (kind === "balance" && asked) asked.question = null;
    else if (kind === "gap" && state.gaps.some((g) => g.key === key)) state.gaps = state.gaps.filter((g) => g.key !== key);
    else if (kind === "recurring" && state.subscriptions.some((s) => s.id === key)) state.subscriptions = state.subscriptions.filter((s) => s.id !== key);
    else if (kind === "bill") {
      const t = toTx(get(state.rows, Number(key), "payment"));
      const { shop } = t;
      // Up to 20 % apart is the same one.
      if (state.subscriptions.some((s) => s.shop === shop && s.currency === t.currency && t.amount <= s.min * 1.2 && t.amount * 1.2 >= s.max)) return;
      state.subscriptions.push({
        id: `${shop}:${t.amount}`, shop, name: t.name, category: t.category, currency: t.currency, amount: t.amount, min: t.amount, max: t.amount,
        lastDate: t.date, nextDate: plusDays(t.date, 30), byHand: true,
      });
    } else throw "This is no longer open.";
  },
  forget_layout: ({ id }) => void (state.layouts = state.layouts.filter((l) => l !== id)),
  fix_statement_row({ id, ...fix }) {
    if (fix.date !== undefined) realDay(fix.date);
    const s = state.statements.find((x) => x.rows.some((r) => r.id === id));
    if (!s) throw `There is no statement row with the id ${id}.`;
    const r = heldStatement(s.id).rows.find((x) => x.id === id)!;
    Object.assign(r, fix);
    if (s.scan && fix.amount !== undefined) r.confirmed = true;
    r.changed = (["date", "description", "amount", "direction"] as const).some((k) => r[k] !== r.printed[k]);
    return { statement: statement(s.id) };
  },
  add_statement_row({ id, after, ...printed }) {
    positive(printed.amount);
    realDay(printed.date);
    const { rows } = heldStatement(id);
    const row = { ...printed, id: state.nextId++, page: 0, line: 0, added: true, ignored: false, changed: false, balance: null, printed };
    rows.splice(rows.findIndex((r) => r.id === after) + 1, 0, row);
    return { statement: statement(id) };
  },
  confirm_statement_row({ id }) {
    const s = state.statements.find((x) => x.rows.some((r) => r.id === id))!;
    heldStatement(s.id).rows.find((r) => r.id === id)!.confirmed = true;
    return { statement: statement(s.id) };
  },
  confirm_statement_balance({ id, which, amount }) {
    const s = heldStatement(id);
    s[which] = amount;
    s[which === "opening" ? "openingOk" : "closingOk"] = true;
    return { statement: statement(id) };
  },
  finish_statement({ id, accept }) {
    const s = heldStatement(id);
    takesPayments(account(s.accountId));
    if (s.scan && s.rows.some((r) => !r.ignored && !r.confirmed)) throw "Say yes to every payment first.";
    if (s.scan && !(s.openingOk && s.closingOk)) throw "Confirm the balance at the start and at the end first.";
    if (s.scan) accept = false;
    if (s.rows.some((r) => !r.ignored && r.direction === null)) throw "Some rows don't say if money came in or went out.";
    const result = check(s).check;
    if (result === "held" && !accept) throw "The balance doesn't add up yet.";
    return file(s, result === "held" ? "accepted" : result);
  },
  discard_statement({ id }) {
    const s = heldStatement(id);
    state.statements = state.statements.filter((x) => x !== s);
  },
  confirm_matches({ ids }) {
    for (const m of waiting(ids)) {
      const named = state.rows.find((r) => r.id === m.first);
      // Nothing is decided then, so with several the message says which one it was.
      const refuse = (why: unknown) => { throw ids.length > 1 && named ? `${called(named)}: ${why}` : why; };
      if (m.reason === "missing") refuse("Your statement doesn't have this payment. Keep it or remove it.");
      const [first, second] = [m.first, m.second].map((id) => state.rows.find((r) => r.id === id));
      if (!first || !second) continue; // settled by an earlier one in the list
      if (m.kind === "transfer") {
        pairUp(first, second);
        continue;
      }
      const mine = otherSide(first), theirs = otherSide(second);
      if (mine && theirs) {
        try {
          checkTransfers(mine, theirs);
        } catch (why) {
          refuse(why);
        }
      }
      // "Same payment" of a typed one takes the amount and date of the statement. So does the
      // other side of its transfer, from the side that a file says.
      const stated = (r: Row) => ({ amount: r.amount, date: r.date, afterAnchor: r.afterAnchor });
      // What moves to another day counts for the balance as the one whose day it takes did.
      const restate = (r: Row, to: ReturnType<typeof stated>) =>
        Object.assign(r, to, { afterAnchor: r.date === to.date ? r.afterAnchor || to.afterAnchor : to.afterAnchor });
      const bank = m.reason === "statement" ? stated(second) : null;
      const other = bank && mine && theirs && !isDeposit(theirs.accountId) ? { row: mine, values: stated(mine.statements.length ? mine : theirs) } : null;
      merge(first, second, !bank); // `restate` says what counts after "Same payment"
      if (bank) {
        restate(first, bank);
        // The row of a deposit is only a copy.
        const there = otherSide(first);
        if (there && isDeposit(there.accountId) && account(there.accountId).currency === account(first.accountId).currency) there.amount = bank.amount;
      }
      if (other) restate(other.row, other.values);
    }
  },
  reject_matches({ ids }) {
    for (const m of waiting(ids)) if (m.kind === "same") state.answered.push(m.first, m.second);
  },
  remove_typed({ ids }) {
    for (const m of waiting(ids)) {
      if (!isTyped(m)) throw "Neither of these was only typed.";
      const typed = state.rows.find((r) => r.id === m.first);
      if (!typed) continue;
      const other = otherSide(typed);
      if (typed.pair) unlink(typed.pair);
      // The other side goes too if it was typed: the money never moved. A deposit's row is gone.
      removeRows(new Set(other && !other.statements.length ? [typed.id, other.id] : [typed.id]));
    }
  },
  save_money_settings({ currency, monthlyIncome }) {
    if (currency && currency !== state.currency) Object.assign(state, { currency, monthlyIncome: null, rates: [] });
    if (monthlyIncome !== undefined) state.monthlyIncome = monthlyIncome;
  },
};

/** Runs `f` as one change that can be undone, or not at all. */
function recorded<T>(label: string, isImport: boolean, f: () => T): { change: number | null; out: T } {
  const before = structuredClone(state);
  let out: T;
  try {
    out = f();
    askTyped();
  } catch (e) {
    state = before;
    throw e;
  }
  const text = (r: Row) => JSON.stringify(r);
  const old = new Map(before.rows.map((r) => [r.id, text(r)]));
  const now = new Map(state.rows.map((r) => [r.id, text(r)]));
  const count = [...new Set([...old.keys(), ...now.keys()])].filter((id) => old.get(id) !== now.get(id)).length;
  if (JSON.stringify(before) === JSON.stringify(state)) return { change: null, out };
  changes.unshift({ id: ++changeId, label, by: "user", time: `${TODAY} 10:00`, count, import: isImport, before });
  return { change: changeId, out };
}

/** shortcut: only the newest changes, in one piece. Rust allows more: only later changes to the same rows are in the way. */
function undo({ ids }: FinanceActions["undo"]): ActionAnswer<"undo"> {
  if (!ids.length || ids.some((id) => !changes.some((c) => c.id === id))) throw "This change can no longer be undone.";
  const last = changes.findIndex((c) => c.id === Math.min(...ids));
  const blockedBy = changes.slice(0, last).filter((c) => !ids.includes(c.id)).map(({ before: _before, ...c }) => c);
  if (!blockedBy.length) {
    state = changes[last].before;
    changes = changes.slice(last + 1);
  }
  return { change: null, blockedBy };
}

export async function financeAction<K extends keyof FinanceActions>(name: K, args: FinanceActions[K]): Promise<ActionAnswer<K>> {
  if (name === "undo") return undo(args as FinanceActions["undo"]) as unknown as ActionAnswer<K>;
  const act = actions[name as keyof typeof actions] as ((args: FinanceActions[K]) => object | void) | undefined;
  if (!act) throw `unknown action: ${name}`;
  const words = name.replaceAll("_", " ");
  const { change, out } = recorded(words[0].toUpperCase() + words.slice(1), name === "finish_statement", () => act(structuredClone(args)));
  return structuredClone({ change, ...out }) as ActionAnswer<K>;
}

// ── Files ────────────────────────────────────────────────────────────────────
// The file name picks the case:
//   scan, locked (password "secret")   refused
//   photographed                       a scan: held until a yes for every payment and both balances
//   unclear-years-only         only two of the three date orders are possible
//   unclear, amounts, foreign, totals  a question: date order, two amount columns, another currency in the first row, a row like a total
//   refunded, unsigned, thousands      a question: a row that was paid back, in or out, "640.000"
//   zero                               a line of 0.00 is left out, which a note says
//   unread                             the balances fit, but a line was not understood
//   twin                               ends with the same balance as another file
//   broken                             held
//   nodirection                        held: one row doesn't say if money came in or went out
//   nobalance                          no balances; with typed ones (1000 and 903.80) it is checked
//   overlap                            one payment is there already, one is maybe
//   pending                            3 left out, the first rows of the file
//   paid-off-september, -november      starts or ends at 0, as a card that is paid off
//   known                              read with a remembered layout, which also suggests the account
// Anything else is fine.

const FIRST_LINE = 2; // the header is line 1
export type FileArgs = { path: string; accountId: number | null; choices: Choices; password: string | null; balances: Balances | null };

/** `real`: what the balance knows, where the amount was read wrong. */
type FileRow = PrintedRow & { special?: "pending" | "foreign" | "total" | "back"; real?: number };

/** All rows of the file. A row's place in here is its position, whatever is left out later. */
function fileRows(path: string): FileRow[] {
  const out = (date: string, description: string, amount: number, special?: FileRow["special"]): FileRow => ({ date, description, amount, direction: "out", special });
  // testdata/edge/balance-does-not-add-up.csv
  if (path.includes("balance-does-not-add-up"))
    return [
      out("2026-11-03", "ZORBLAT MARKET", 42.5),
      { ...out("2026-11-05", "ZIBBLE WORKS PAYROLL", 1500), direction: "in" },
      { ...out("2026-11-17", "FIZZWOCK CAFE", 7.85), real: 8.75 },
      out("2026-11-30", "GLUGALOT FUEL", 36),
    ];
  // Spec 14: what was typed for the 13th, and the bank booked on the 17th. From 5000 to 3993.
  if (path.includes("paid-off")) {
    const [month, first] = path.includes("september") ? ["09", "out" as const] : ["11", "in" as const];
    return [{ ...out(`2026-${month}-01`, "FEE", 100), direction: first }, out(`2026-${month}-30`, "FEE", 100)];
  }
  if (path.includes("balance-check")) return [out("2026-11-01", "FEE", 2), out("2026-11-17", "TRF 88", 1000), out("2026-11-30", "FEE", 5)];
  if (path.includes("overlap")) return [out("2026-12-12", "GREEN BASKET 1212", 81.9), out("2026-12-17", "KIOSK AT THE CORNER", 17.3)];
  return [
    ...(path.includes("pending") ? [1, 2, 3].map((n) => out("2026-12-20", `PENDING ${n}`, n, "pending")) : []),
    ...(path.includes("foreign") ? [out("2026-12-18", "FJORD HOTEL", 40, "foreign")] : []),
    out("2026-12-18", "GREEN BASKET 1812", 31.2),
    // "broken": the balance knows that it was 60.
    { ...out("2026-12-19", "HARBOR DENTAL", path.includes("broken") ? 50 : 60), real: 60, ...(path.includes("nodirection") && { direction: null }) },
    out("2026-12-19", "STREET PIANO", 5),
    ...(path.includes("refunded") ? [out("2026-12-19", "LAMP SHOP", 12, "back")] : []),
    ...(path.includes("totals") ? [out("2026-12-19", "Total", 96.2, "total")] : []),
  ];
}

function read(a: FileArgs): Preview & { stored?: StoredStatement } {
  if (a.accountId !== null) takesPayments(account(a.accountId));
  const name = a.path.split("/").pop()!;
  const problem = (code: string, text: string) => ({ problem: { code, text } });
  if (state.statements.some((s) => s.file === name)) return problem("already_imported", "this file was already imported");
  if (name.includes("scan")) return problem("no_text", "this PDF is a scan. zanto can't read it safely yet");
  if (name.includes("locked") && a.password !== "secret")
    return a.password ? problem("wrong_password", "the password is not correct") : problem("password_needed", "this file needs a password");

  const mine = a.accountId === null ? null : account(a.accountId);
  if (name.includes("dirhams") && mine && mine.currency !== "AED")
    return problem("wrong_currency", `This statement is in AED, but this account is in ${mine.currency}. Choose or add an account in AED.`);
  const [amounts, foreign, totals] = ["amounts", "foreign", "totals"].map((word) => name.includes(word));
  const known = name.includes("known") && state.layouts.includes(1);
  const all = fileRows(name).map(({ special, real, ...printed }, position) => ({ special, real, printed, position }));
  const left = { pending: true, foreign: a.choices.otherCurrency === "skip", total: a.choices.totalRows !== "import", back: a.choices.takenBack === "skip" };
  const kept = all.filter((r) => !r.special || !left[r.special]);
  const rows = kept.map((r) => r.printed);
  const noBalance = name.includes("nobalance");
  const unread = name.includes("unread");
  const day = noBalance && !a.balances ? mine?.anchor?.date : undefined;
  const sameDay = day && rows.some((r) => r.date === day)
    ? { date: day, balance: mine!.anchor!.amount, rows: kept.filter((r) => r.printed.date === day).map((r) => ({ ...r.printed, position: r.position })) }
    : null;
  const asks: ReadFile["asks"] = [
    ...(mine ? [] : ["account" as const]),
    ...(name.includes("unclear") && a.choices.dayFirst === undefined && !a.choices.yearFirst ? ["dayFirst" as const] : []),
    ...(amounts && a.choices.columns?.amount === undefined ? ["amountColumn" as const] : []),
    ...(foreign && !a.choices.otherCurrency ? ["otherCurrency" as const] : []),
    ...(totals && !a.choices.totalRows ? ["totalRows" as const] : []),
    ...(name.includes("refunded") && !a.choices.takenBack ? ["takenBack" as const] : []),
    ...(name.includes("unsigned") && !a.choices.unsignedIs ? ["unsignedIs" as const] : []),
    ...(name.includes("kinds") && !a.choices.kinds ? ["kinds" as const] : []),
    ...(name.includes("fees") && a.choices.feeInside === undefined ? ["feeInside" as const] : []),
    ...(name.includes("cardlike") && mine && mine.type !== "credit" && !a.choices.statementIs ? ["accountType" as const] : []),
    ...(name.includes("elsewhere") && mine?.name === "Rainy day" && !a.choices.alsoHere ? ["sameElsewhere" as const] : []),
    ...(name.includes("thousands") && !a.choices.decimal ? ["decimal" as const] : []),
    ...(sameDay && !a.choices.afterBalance ? ["afterBalance" as const] : []),
  ];
  const head: ReadFile = {
    problem: null, ...(name.includes("photographed") && { scan: true as const }), file: name, account: mine?.name ?? null, currency: mine?.currency ?? null,
    suggestedAccountId: known ? (state.accounts[0]?.id ?? null) : null,
    columns: ["Date", "Description", "Amount", amounts ? "Amount (AED)" : "Balance", foreign ? "Currency" : "Branch"],
    unusedColumns: foreign ? [] : [4],
    sample: [[name.includes("years") ? "26-12-18" : "18/12/2026", "GREEN BASKET 1812", "-31.20", amounts ? "-114.60" : "968.80", foreign ? "SEK" : "12"]],
    choices: { columns: { date: 0, description: 1, amount: 2, ...(!amounts && { balance: 3 }) }, dayFirst: true, decimal: ".", ...a.choices },
    layoutId: known ? 1 : null, asks, amountColumns: amounts ? [2, 3] : [], otherCurrencies: foreign ? ["SEK"] : [],
    totalRows: all.filter((r) => r.special === "total").map((r) => r.printed), sameDay, result: null,
    takenBackRows: all.filter((r) => r.special === "back").map((r) => r.printed),
    unsignedRow: asks.includes("unsignedIs") ? { ...rows[0], direction: null } : null,
    kinds: asks.includes("kinds") ? ["Fee", "Interest"].map((kind, i) => ({ kind, row: { ...rows[i], direction: null } })) : [],
    feeRow: asks.includes("feeInside") ? { row: rows[0], fee: 1.5 } : null,
    // "years-only": the 18 of "26-12-18" can't be a month.
    dateOrders: !asks.includes("dayFirst") ? [] : name.includes("years-only") ? ["day", "year"] : ["day", "month", "year"],
    looksLike: asks.includes("accountType") ? "card" : null,
    sameIn: asks.includes("sameElsewhere") ? "Everyday" : null,
    unclearAmount: asks.includes("decimal") ? "640.000" : null,
  };
  if (!mine || asks.length) return head;

  // September goes from 200 to 0, November from 0 to 0.
  const paidOff = name.includes("september") ? 200 : 0;
  let running = name.includes("balance-check") ? 5000 : name.includes("paid-off") ? paidOff : 1000;
  const stored: StoredStatement = {
    id: 0, file: name, accountId: mine.id, start: rows[0].date, end: rows.at(-1)!.date, status: "held", checked: false,
    opening: noBalance ? (a.balances?.opening ?? null) : running, closing: noBalance ? (a.balances?.closing ?? null) : null,
    rows: kept.map(({ printed: r, position, real }): StatementRow => {
      running = round(running + signed({ direction: r.direction, amount: real ?? r.amount }));
      return { ...r, id: 0, page: 1, line: position + FIRST_LINE, added: false, ignored: false, changed: false, balance: noBalance ? null : running, printed: r };
    }),
  };
  const result = check(stored);
  if (!noBalance) stored.closing = running;
  const sum = (d: string) => total(rows.filter((r) => r.direction === d).map((r) => r.amount));
  const until = mine.anchor?.date;
  return {
    ...head, stored,
    result: {
      status: unread ? "unverified" : result.check, break: result.break && { ...result.break, rowId: null }, start: stored.start, end: stored.end,
      moneyIn: sum("in"), moneyOut: sum("out"), opening: stored.opening, openingConfirmed: stored.opening !== null, closing: stored.closing,
      rows, pending: all.filter((r) => r.special === "pending").length,
      notes: [
        ...(name.includes("zero") ? ["1 line without an amount left out: line 5."] : []),
        ...(unread ? ['zanto didn\'t read 1 line: "18 Dec LAMP SHOP 5,00.0".'] : []),
        ...(totals && left.total ? ["You left out 1 line: 2026-12-19 Total -96.20."] : []),
      ],
      beforeBalance: until ? kept.filter((r) => r.printed.date <= until && !a.choices.afterBalance?.includes(r.position)).length : 0,
    },
  };
}

export async function previewStatement(a: FileArgs): Promise<Preview> {
  const { stored: _stored, ...answer } = read(a);
  return structuredClone(answer) as Preview;
}

export async function importStatement(a: FileArgs): Promise<ImportAnswer> {
  const { stored, ...answer } = read(a);
  if (stored && a.path.includes("photographed")) {
    stored.scan = true;
    stored.rows = stored.rows.map((r, i) => ({ ...r, doubt: i === 1 ? "Read in two ways: 60.00 or 68.00" : "", confirmed: false, place: 0.2 + i / 20 }));
    stored.openingOk = stored.closingOk = false;
  }
  if (!stored) return structuredClone(answer.problem ? answer : { ...answer, imported: null }) as ImportAnswer;
  const { change, out } = recorded(`Imported ${stored.file}`, true, () => {
    const s = { ...stored, id: state.nextId++, rows: stored.rows.map((r) => ({ ...r, id: state.nextId++ })) };
    state.statements.push(s);
    const status = s.scan ? "held" : check(s).check;
    return status === "held"
      ? { statementId: s.id, status, added: 0, alreadyThere: 0, categorized: 0, toReview: 0, sameEndAs: null }
      : file(s, status, a.choices.afterBalance?.map((position) => position + FIRST_LINE));
  });
  return structuredClone({ ...answer, imported: { change, ...out } }) as ImportAnswer;
}

reset();
