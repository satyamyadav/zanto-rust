// Stateful mock finance backend for dev:mock — lets the new 4-tab finance UI be
// walked end-to-end without the Rust backend. Mirrors the SHAPES the real
// query_app("finance", …) / run_app_action("finance", …) return, with enough
// in-memory state to exercise add/edit/categorize/budget/goal/import flows.
//
// This is a MOCK: numbers are computed here in TS for the prototype. The real
// app computes them in deterministic Rust. Shapes are what matters.

export type MockTxn = {
  id: number;
  account: string;
  category: string; // "" or "uncategorized" when not set
  amount: number; // positive
  type: "income" | "expense";
  merchant: string;
  date: string; // YYYY-MM-DD
  source: "manual" | "import";
};
export type MockAccount = { id: number; name: string; type: string; currency: string; opening_balance: number };
export type MockBudget = { category: string; limit: number };
export type MockGoal = { name: string; kind: "savings" | "debt"; account: string; target: number; target_date?: string };

// Currency is a SETTING, not a hardcoded default — the whole view uses whatever
// the user configured (single-currency display). Mutable so the settings flow can
// change it. Defaults to AED here to prove it's not USD-hardcoded.
let currency = "AED";
const CATEGORIES = ["groceries", "dining", "transport", "utilities", "rent", "subscriptions", "shopping", "income"];

// Merchant→category memory (the "correct once, rule forever" loop, mocked).
const rules: { merchant_contains: string; category: string }[] = [
  { merchant_contains: "whole foods", category: "groceries" },
  { merchant_contains: "trader joe", category: "groceries" },
  { merchant_contains: "starbucks", category: "dining" },
  { merchant_contains: "uber", category: "transport" },
  { merchant_contains: "shell", category: "transport" },
  { merchant_contains: "netflix", category: "subscriptions" },
  { merchant_contains: "spotify", category: "subscriptions" },
  { merchant_contains: "pg&e", category: "utilities" },
  { merchant_contains: "rent", category: "rent" },
  { merchant_contains: "salary", category: "income" },
  { merchant_contains: "amzn", category: "shopping" },
];

function categorize(merchant: string, requested?: string): string {
  if (requested && CATEGORIES.includes(requested.toLowerCase())) return requested.toLowerCase();
  const m = merchant.toLowerCase();
  const hit = rules.find((r) => m.includes(r.merchant_contains));
  return hit ? hit.category : "uncategorized";
}

let nextId = 1;
const accounts: MockAccount[] = [
  { id: 1, name: "Checking", type: "checking", currency: "AED", opening_balance: 1200 },
  { id: 2, name: "Visa", type: "credit", currency: "AED", opening_balance: -650 }, // exercises the debt goal + credit type
];
const txns: MockTxn[] = [];
let budgets: MockBudget[] = [
  { category: "groceries", limit: 400 },
  { category: "dining", limit: 150 },
];
let goals: MockGoal[] = [
  { name: "Emergency fund", kind: "savings", account: "Checking", target: 5000, target_date: "2026-12-31" },
  { name: "Pay off Visa", kind: "debt", account: "Visa", target: 1000, target_date: "2026-10-31" },
];

// Seed a realistic month so the dashboard is alive on first open.
function seed(rows: [string, string, number, "income" | "expense"][]) {
  for (const [date, merchant, amount, type] of rows) {
    txns.push({
      id: nextId++, account: "Checking", category: categorize(merchant), amount, type, merchant,
      date, source: "import",
    });
  }
}
seed([
  ["2026-06-01", "SALARY ACME CORP", 3200, "income"],
  ["2026-06-02", "WHOLE FOODS MARKET #123", 84.2, "expense"],
  ["2026-06-03", "STARBUCKS STORE 4471", 6.75, "expense"],
  ["2026-06-04", "UBER TRIP", 18.4, "expense"],
  ["2026-06-05", "NETFLIX.COM", 15.49, "expense"],
  ["2026-06-06", "SHELL OIL 5567", 52.1, "expense"],
  ["2026-06-07", "AMZN MKTP US", 39.99, "expense"],
  ["2026-06-08", "STARBUCKS STORE 4471", 5.95, "expense"],
  ["2026-06-10", "PG&E UTILITY", 110.0, "expense"],
  ["2026-06-12", "TRADER JOES #455", 61.3, "expense"],
  ["2026-06-15", "SPOTIFY USA", 11.99, "expense"],
  ["2026-06-18", "UBER TRIP", 22.1, "expense"],
  ["2026-06-20", "WHOLE FOODS MARKET #123", 77.8, "expense"],
  ["2026-06-25", "MYSTERY MERCHANT LLC", 43.0, "expense"], // stays uncategorized → review nudge
]);

const THIS_MONTH = "2026-06";
let MONTH = THIS_MONTH; // the month the dashboard shows
const signed = (t: MockTxn) => (t.type === "income" ? t.amount : -t.amount);
const inMonth = (t: MockTxn) => t.date.startsWith(MONTH);

function accountBalance(name: string): number {
  const acct = accounts.find((a) => a.name === name);
  const base = acct?.opening_balance ?? 0;
  return base + txns.filter((t) => t.account === name).reduce((s, t) => s + signed(t), 0);
}

function overview() {
  const monthTxns = txns.filter(inMonth);
  const income = monthTxns.filter((t) => t.type === "income").reduce((s, t) => s + t.amount, 0);
  const spent = monthTxns.filter((t) => t.type === "expense").reduce((s, t) => s + t.amount, 0);
  const byCat: Record<string, number> = {};
  for (const t of monthTxns.filter((t) => t.type === "expense"))
    byCat[t.category] = (byCat[t.category] ?? 0) + t.amount;
  // Per-category 6-month trend (mock: deterministic pseudo-history ending at the
  // real current-month total) so each category can show how it's trending.
  const trendMonths = ["Jan", "Feb", "Mar", "Apr", "May", "Jun"];
  const catTrend = (cat: string, current: number): number[] => {
    const seed = [...cat].reduce((s, c) => s + c.charCodeAt(0), 0);
    return trendMonths.map((_, i) =>
      i === 5 ? current : Math.round(current * (0.4 + ((seed + i * 37) % 70) / 100)),
    );
  };
  const top_categories = Object.entries(byCat)
    .map(([category, total]) => ({ category, total, trend: catTrend(category, total) }))
    .sort((a, b) => b.total - a.total);
  const uncategorized = monthTxns.filter((t) => t.type === "expense" && t.category === "uncategorized").length;

  // Safe-to-spend (W3): income − committed budgets remaining. Simplified for mock.
  const budgetRemaining = budgets.reduce((s, b) => s + Math.max(0, b.limit - (byCat[b.category] ?? 0)), 0);
  const committed = spent; // already spent this month
  const safe_to_spend = Math.max(0, income - committed - budgetRemaining);

  const budget_status = budgets.map((b) => ({
    category: b.category, limit: b.limit, spent: byCat[b.category] ?? 0,
  }));
  // Mirror compute_goal_status (aggregate.rs): savings carry `current`+`progress`,
  // debt carry `owed`+`progress`. Keeps the Dashboard's debt branch exercised in mock.
  const goal_status = goals.map((g) => {
    const bal = accountBalance(g.account);
    if (g.kind === "debt") {
      const owed = Math.max(0, -bal);
      const progress = g.target > 0 ? Math.min(1, Math.max(0, 1 - owed / g.target)) : owed === 0 ? 1 : 0;
      return { name: g.name, kind: g.kind, target: g.target, owed, progress, target_date: g.target_date };
    }
    const current = Math.max(0, bal);
    const progress = g.target > 0 ? Math.min(1, current / g.target) : 0;
    return { name: g.name, kind: g.kind, target: g.target, current, progress, target_date: g.target_date };
  });

  return {
    empty: txns.length === 0,
    currency,
    currencies: [currency],
    trend_months: trendMonths,
    month: MONTH,
    is_this_month: MONTH === THIS_MONTH,
    month_choices: [...new Set([THIS_MONTH, MONTH, ...txns.map((t) => t.date.slice(0, 7))])].sort().reverse(),
    latest_date: txns.map((t) => t.date).sort().at(-1) ?? null,
    income, spent, net: income - spent,
    safe_to_spend,
    net_worth: accounts.reduce((s, a) => s + accountBalance(a.name), 0),
    top_categories,
    uncategorized_count: uncategorized,
    budget_status,
    goal_status,
    accounts: accounts.map((a) => ({ name: a.name, type: a.type, balance: accountBalance(a.name) })),
    // Monthly stacked cashflow: income / spend / savings per month (6 months).
    // Mock: deterministic pseudo-history ending at the real current month.
    monthly: trendMonths.map((label, i) => {
      if (i === 5) return { month: label, income, spend: spent, savings: Math.max(0, income - spent) };
      const inc = 2800 + ((i * 53) % 700);
      const sp = 1500 + ((i * 97) % 900);
      return { month: label, income: inc, spend: sp, savings: Math.max(0, inc - sp) };
    }),
    // This month's spend by category (for the donut).
    category_breakdown: top_categories.map((c) => ({ category: c.category, total: c.total })),
    quality: quality(),
    // Insights (folded in): a 6-month spend series + detected subscriptions.
    series: { labels: ["Jan", "Feb", "Mar", "Apr", "May", "Jun"], data: [0, 0, 0, 0, 0, spent] },
    subscriptions: [
      { merchant: "Netflix", amount: 15.49 },
      { merchant: "Spotify", amount: 11.99 },
    ],
  };
}

// ── statements ───────────────────────────────────────────────────────────────
// The file name picks the case: "locked" needs a password ("secret"), "unclear" asks
// for the date order, "scan" is refused, "broken" is held, "overlap" has a purchase that
// is in the ledger already. Anything else is fine.

type MockRow = {
  id: number; page: number; line: number; added: boolean; ignored: boolean; changed: boolean;
  date: string; description: string; amount: number; direction: "in" | "out"; balance: number | null;
  printed: { date: string; description: string; amount: number; direction: "in" | "out" };
};
type MockStatement = {
  id: number; path: string; file: string; account: string; currency: string; status: string;
  start: string; end: string; opening: number; closing: number | null; rows: MockRow[];
};
const statements: MockStatement[] = [];
type MockMatch = { id: number; kind: "same" | "transfer"; reason: string; first: number; second: number };
let matches: MockMatch[] = [];
let rate: number | null = null; // of INR, the only other currency the tests use

const quality = () => ({
  matches_waiting: matches.length,
  held_statements: statements.filter((s) => s.status === "held").length,
  unverified_statements: statements.filter((s) => s.status === "accepted").length,
  gaps: [],
});

function matchSide(id: number) {
  const t = txns.find((t) => t.id === id)!;
  const s = statements.find((s) => s.account === t.account && s.rows.some((r) => r.description === t.merchant && r.date === t.date));
  return {
    id, date: t.date, description: t.merchant, amount: t.amount, direction: t.type === "income" ? "in" : "out",
    account: t.account, currency, statement_id: s?.id ?? null, file: s?.file ?? null,
  };
}
let nextRowId = 1;

function statementRow(r: any): MockRow {
  const { date, description, amount, direction } = r;
  return {
    id: nextRowId++, page: r.added ? 0 : 1, line: r.added ? 0 : nextRowId, added: false, ignored: false, changed: false,
    printed: { date, description, amount, direction }, ...r,
  };
}

/** The same balance walk as `statement::check`. */
function checked(s: MockStatement) {
  const { path: _path, ...rest } = s;
  let running = s.opening;
  const active = s.rows.filter((r) => !r.ignored);
  for (const [row, r] of active.entries()) {
    running = Math.round((running + (r.direction === "in" ? r.amount : -r.amount)) * 100) / 100;
    if (r.balance !== null && r.balance !== running)
      return { ...rest, check: "held", break: { row, row_id: r.id, line: r.line, expected: running, printed: r.balance } };
  }
  return { ...rest, check: "verified", break: null };
}

function toLedger(s: MockStatement) {
  for (const r of s.rows.filter((r) => !r.ignored)) {
    txns.push({
      id: nextId++, account: s.account, category: categorize(r.description), amount: r.amount,
      type: r.direction === "in" ? "income" : "expense", merchant: r.description, date: r.date, source: "import",
    });
  }
}

function draft(a: any): MockStatement {
  const account = accounts.find((x) => x.id === a.accountId)!;
  const broken = a.path.includes("broken");
  const overlap = a.path.includes("overlap");
  return {
    id: 0, path: a.path, file: a.path.split("/").pop(), account: account.name, currency: account.currency,
    status: "", start: "2026-06-21", end: "2026-06-23", opening: 500, closing: broken ? null : overlap ? 422.2 : 3680.5,
    rows: overlap ? [
      statementRow({ date: "2026-06-21", description: "WHOLE FOODS #123", amount: 77.8, direction: "out", balance: 422.2 }),
    ] : [
      statementRow({ date: "2026-06-21", description: "SALARY ACME CORP", amount: 3200, direction: "in", balance: 3700 }),
      statementRow({ date: "2026-06-22", description: "UBER TRIP HELP.UBER.COM", amount: broken ? 9.5 : 19.5, direction: "out", balance: 3680.5 }),
    ],
  };
}

export async function readStatement(a: any): Promise<any> {
  const problem = (code: string, text: string) => ({ problem: { code, text } });
  if (statements.some((s) => s.path === a.path)) return problem("already_imported", "this file was already imported into Checking on 2026-06-28");
  if (a.path.includes("scan")) return problem("no_text", "no text on page 1: scans are not supported yet");
  if (a.path.includes("locked") && a.password !== "secret")
    return a.password ? problem("wrong_password", "the password is not correct") : problem("password_needed", "this file needs a password");
  const s = draft(a);
  const unclear = a.path.includes("unclear") && a.choices.day_first === undefined;
  const base = {
    file: s.file, account: s.account, currency: s.currency, columns: ["Date", "Description", "Debit", "Credit", "Balance"],
    sample: [["01/02/2026", "SALARY ACME CORP", "", "3,200.00", "3,700.00"]],
    choices: { columns: { date: 0, description: 1, debit: 2, credit: 3, balance: 4 } },
  };
  if (unclear)
    return {
      ...base, asks: ["day_first"], status: null, columns: ["Date", "Description", "Amount", "Balance"],
      sample: [["01/02/2026", "SALARY ACME CORP", "3,200.00", "3,700.00"]],
      choices: { columns: { date: 0, description: 1, amount: 2, balance: 3 } },
    };
  const { check, break: at } = checked(s);
  const sum = (d: string) => s.rows.filter((r) => r.direction === d).reduce((n, r) => n + r.amount, 0);
  return {
    ...base, asks: [], status: check, start: s.start, end: s.end, row_count: s.rows.length,
    money_in: sum("in"), money_out: sum("out"), opening: s.opening, opening_confirmed: true, closing: s.closing,
    break: at && { row: at.row, line: at.line, expected: at.expected, printed: at.printed },
    rows: s.rows.map(({ date, description, amount, direction }) => ({ date, description, amount, direction })),
  };
}

export async function importStatement(a: any): Promise<any> {
  const result = await readStatement(a);
  if (!result.status) return result;
  const s = { ...draft(a), id: statements.length + 1, status: result.status };
  remember(`Imported ${s.file}`, copy());
  statements.push(s);
  if (s.status !== "held") toLedger(s);
  const twin = a.path.includes("overlap") && txns.find((t) => t.amount === 77.8);
  if (twin) matches.push({ id: nextId, kind: "same", reason: "near", first: twin.id, second: nextId - 1 });
  return { ...result, statement_id: s.id, asks_opening: false, already_there: 0, to_review: twin ? 1 : 0 };
}

// ── dispatch ────────────────────────────────────────────────────────────────
const inStatement = (t: MockTxn, id?: number) =>
  id === undefined || statements.some((s) => s.id === id && s.account === t.account && s.rows.some((r) => r.description === t.merchant && r.date === t.date));

export async function financeQuery(query: string, _args: any): Promise<any> {
  switch (query) {
    case "overview": MONTH = _args?.month ?? THIS_MONTH; return overview();
    case "profile": return { setup: true, currency, monthly_income: 3200, categories: CATEGORIES };
    case "categories": return CATEGORIES;
    case "list_transactions":
      return { rows: txns.filter((t) => inStatement(t, _args?.statement)).map((t) => ({ ...t, currency })).sort((a, b) => b.date.localeCompare(a.date)) };
    case "accounts": {
      const total = accounts.reduce((s, a) => s + accountBalance(a.name) * (a.currency === currency ? 1 : (rate ?? NaN)), 0);
      const rates = rate ? [{ from: "INR", rate, date: "2026-06-28" }] : [];
      return {
        accounts: accounts.map((a) => ({ ...a, balance: accountBalance(a.name) })), main_currency: currency, rates,
        combined: Number.isNaN(total) || !rate ? null : { currency, total, rates }, quality: quality(),
      };
    }
    case "reviews":
      return { matches: matches.map((m) => ({ ...m, first: matchSide(m.first), second: matchSide(m.second) })), quality: quality() };
    case "budgets": return { budgets };
    case "goals": return { goals: overview().goal_status };
    case "statements":
      return { statements: statements.map((s) => ({ id: s.id, file: s.file, account: s.account, status: s.status, start: s.start, end: s.end })) };
    case "statement": return checked(statements.find((s) => s.id === _args.id)!);
    case "changes": return { changes: changes.map(({ before: _before, ...c }) => c) };
    default: return {};
  }
}

// Undo: a copy of everything before each action. The real app compares rows instead.
const copy = () => structuredClone({ txns, accounts, statements, matches, budgets, goals, rate });
const changes: { id: number; label: string; by: "user" | "ai"; time: string; before: ReturnType<typeof copy> }[] = [];

function remember(label: string, before: ReturnType<typeof copy>, by: "user" | "ai" = "user") {
  changes.unshift({ id: (changes[0]?.id ?? 0) + 1, label, by, time: "2026-06-28 10:00", before });
}

export async function financeAction(action: string, args: any, by: "user" | "ai" = "user"): Promise<any> {
  if (action === "undo") {
    if (changes[0]?.id !== args.id) throw "this can't be undone: something it changed was changed or used again later";
    const { before, label } = changes.shift()!;
    txns.splice(0, txns.length, ...before.txns);
    accounts.splice(0, accounts.length, ...before.accounts);
    statements.splice(0, statements.length, ...before.statements);
    ({ matches, budgets, goals, rate } = before);
    return { status: "undone", label };
  }
  const before = copy();
  const result = await act(action, args);
  remember(action.replaceAll("_", " "), before, by);
  return result;
}

async function act(action: string, args: any): Promise<any> {
  switch (action) {
    case "add_transaction": {
      const t: MockTxn = {
        id: nextId++, account: args.account ?? "Checking",
        category: categorize(args.merchant ?? "", args.category),
        amount: Math.abs(args.amount ?? 0), type: args.type ?? "expense",
        merchant: args.merchant ?? "", date: args.date ?? "2026-06-28", source: "manual",
      };
      txns.push(t);
      return t;
    }
    case "update_transaction": {
      const t = txns.find((x) => x.id === args.id);
      if (!t) return { error: "not found" };
      if (args.category !== undefined) t.category = args.category;
      if (args.amount !== undefined) t.amount = Math.abs(args.amount);
      if (args.merchant !== undefined) t.merchant = args.merchant;
      if (args.account !== undefined) t.account = args.account;
      if (args.type !== undefined) t.type = args.type;
      return t;
    }
    case "categorize_transactions": {
      // bulk: { ids:[], category }
      for (const id of args.ids ?? []) {
        const t = txns.find((x) => x.id === id);
        if (t) t.category = args.category;
      }
      return { updated: (args.ids ?? []).length };
    }
    case "save_profile": { if (args.currency) currency = String(args.currency).toUpperCase(); return { currency }; }
    case "save_account": {
      if (accounts.some((a) => a.name === args.name && a.id !== args.id)) throw `an account named "${args.name}" already exists`;
      const a = accounts.find((x) => x.id === args.id);
      if (a) {
        for (const t of txns) if (t.account === a.name) t.account = args.name;
        Object.assign(a, args);
      } else {
        accounts.push({ ...args, id: Math.max(0, ...accounts.map((x) => x.id)) + 1 });
      }
      return financeQuery("accounts", {});
    }
    case "delete_account": {
      const i = accounts.findIndex((a) => a.id === args.id);
      if (txns.some((t) => t.account === accounts[i].name)) throw "this account has transactions or goals, so it can't be deleted";
      accounts.splice(i, 1);
      return financeQuery("accounts", {});
    }
    case "fix_statement_row": {
      const s = statements.find((s) => s.rows.some((r) => r.id === args.id))!;
      const r = s.rows.find((r) => r.id === args.id)!;
      const { id: _id, ...fix } = args;
      Object.assign(r, fix, { changed: true });
      return checked(s);
    }
    case "add_statement_row": {
      const s = statements.find((s) => s.id === args.id)!;
      const { id: _id, after, ...row } = args;
      s.rows.splice(s.rows.findIndex((r) => r.id === after) + 1, 0, statementRow({ ...row, balance: null, added: true }));
      return checked(s);
    }
    case "finish_statement": {
      const s = statements.find((s) => s.id === args.id)!;
      const { check } = checked(s);
      if (check === "held" && !args.accept) throw "the balance doesn't add up yet";
      s.status = check === "held" ? "accepted" : check;
      toLedger(s);
      return { ...checked(s), asks_opening: false };
    }
    case "confirm_matches":
    case "reject_matches": {
      for (const m of matches.filter((m) => args.ids.includes(m.id)))
        if (action === "confirm_matches") txns.splice(txns.findIndex((t) => t.id === m.second), 1);
      matches = matches.filter((m) => !args.ids.includes(m.id));
      return financeQuery("reviews", {});
    }
    case "save_rate": { rate = args.rate; return financeQuery("accounts", {}); }
    case "discard_statement": {
      statements.splice(statements.findIndex((s) => s.id === args.id), 1);
      return financeQuery("statements", {});
    }
    case "save_budgets": { budgets = args.budgets ?? []; return { budgets }; }
    case "save_goals": { goals = args.goals ?? []; return { goals }; }
    default: return {};
  }
}

/** For tests: change a date without the app noticing. */
export function moveTransaction(id: number, date: string): void {
  txns.find((t) => t.id === id)!.date = date;
}
