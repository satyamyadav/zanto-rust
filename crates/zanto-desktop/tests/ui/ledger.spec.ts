import { test, expect } from "@playwright/test";
import { readFileSync, readdirSync } from "node:fs";
import ts from "typescript";
import type { FinanceActions, FinanceQueries, Tx, TxFilter } from "../../src/lib/ipc";
import { financeAction, financeQuery, importStatement, previewStatement, reset, TODAY } from "../../src/lib/mock/ledger";

// The rules the finance pages build on, in the mock that they are built with.

const DIR = "contract/fixtures/finance";
const names = readdirSync(DIR).map((f) => f.replace(".json", "")) as (keyof FinanceQueries)[];
const cents = (n: number) => Math.round(n * 100);
const all = (filter: TxFilter = {}) => financeQuery("transactions", { filter, offset: 0, limit: 1000 });
const one = async (name: string) => (await all({ text: name })).rows[0];
const overview = () => financeQuery("overview", {});
const accountOf = async (id: number) => (await financeQuery("accounts", {})).accounts.find((a) => a.id === id)!;
/** The real last day of a month. */
const lastDay = (month: string) => new Date(Date.UTC(Number(month.slice(0, 4)), Number(month.slice(5)), 0)).toISOString().slice(0, 10);
const file = (name: string, more = {}) => ({ path: `/files/${name}`, accountId: 1, choices: {}, password: null, balances: null, ...more });
const refused = (p: Promise<unknown>) => p.then(() => "not refused", (e) => `${e}`);

test.beforeEach(() => reset());

// ── Fixtures ─────────────────────────────────────────────────────────────────

test("the fixtures have the types of ipc.ts, with nothing more or less", () => {
  const path = `${process.cwd()}/tests/ui/fixtures.check.ts`;
  const text = [
    'import type { FinanceQueries } from "../../src/lib/ipc";',
    ...names.map((n) => `export const ${n}: FinanceQueries["${n}"] = ${readFileSync(`${DIR}/${n}.json`, "utf8")};`),
    // Fails to compile if a query has no fixture.
    `export const every: Record<keyof FinanceQueries, 1> = { ${names.map((n) => `${n}: 1`).join(", ")} };`,
  ].join("\n");
  const options: ts.CompilerOptions = {
    strict: true, noEmit: true, skipLibCheck: true, types: [], target: ts.ScriptTarget.ESNext,
    module: ts.ModuleKind.ESNext, moduleResolution: ts.ModuleResolutionKind.Bundler,
  };
  const host = ts.createCompilerHost(options);
  const { fileExists, readFile } = host;
  host.fileExists = (f) => f === path || fileExists(f);
  host.readFile = (f) => (f === path ? text : readFile(f));
  const getSourceFile = host.getSourceFile;
  host.getSourceFile = (f, target, ...rest) => (f === path ? ts.createSourceFile(f, text, target) : getSourceFile(f, target, ...rest));
  const program = ts.createProgram([path], options, host);
  const problems = ts.getPreEmitDiagnostics(program).map((d) => ts.flattenDiagnosticMessageText(d.messageText, "\n"));
  expect(problems).toEqual([]);
});

// The numbers in the files were not taken from the mock, so this also checks both.
for (const name of names.filter((n) => n !== "changes")) {
  test(`at the start, "${name}" answers its fixture`, async () => {
    const { args, answer } = JSON.parse(readFileSync(`${DIR}/${name}.json`, "utf8"));
    expect(await financeQuery(name, args)).toEqual(answer);
  });
}

test("the fixtures contain every case the pages show", async () => {
  const { rows } = await all();
  const has = (f: (t: Tx) => unknown) => expect(rows.some(f)).toBe(true);
  for (const kind of ["income", "expense", "refund", "payment", "transfer"]) has((t) => t.kind === kind);
  has((t) => t.transfer && t.transfer.otherCurrency !== t.currency);
  has((t) => t.excluded === "other");
  has((t) => t.edited);
  has((t) => t.source === "manual" && !t.transfer);
  const o = await overview();
  expect(o.uncategorized).toBeGreaterThan(0);
  expect(o.quality.heldStatements).toBe(1);
  expect(o.currencies).toHaveLength(2);
  expect((await financeQuery("reviews", {})).matches.map((m) => m.kind)).toEqual(["same", "transfer"]);
  // Two subscriptions at one shop need two keys.
  expect(o.subscriptions.filter((s) => s.shop === "cloudbox").map((s) => s.id)).toEqual(["cloudbox:2.99", "cloudbox:9.99"]);
});

test("the subscriptions are those of 06 section 5.4, no more and no less", async () => {
  const days = (from: string, to: string) => (Date.parse(to) - Date.parse(from)) / 86_400_000;
  const charges = (await all()).rows.filter((t) => t.kind === "expense").sort((a, b) => a.amount - b.amount);
  const found: string[] = [];
  for (const shop of new Set(charges.map((t) => t.shop))) {
    let rest = charges.filter((t) => t.shop === shop);
    while (rest.length) {
      const together = rest.filter((t) => t.amount <= rest[0].amount * 1.2);
      rest = rest.slice(together.length);
      const dates = together.map((t) => t.date).sort();
      const gaps = dates.slice(1).map((d, i) => days(dates[i], d)).sort((a, b) => a - b);
      const middle = gaps[Math.floor(gaps.length / 2)];
      if (dates.length >= 3 && middle >= 26 && middle <= 35 && days(dates.at(-1)!, TODAY) <= 70) found.push(`${shop} ${together[0].amount} ${dates.at(-1)}`);
    }
  }
  const { subscriptions } = await financeQuery("subscriptions", {});
  expect(subscriptions.map((s) => `${s.shop} ${s.min} ${s.lastDate}`).sort()).toEqual(found.sort());
  expect(found).toHaveLength(5);
});

test("a statement agrees with the balance question it raised", async () => {
  const { question } = await accountOf(4);
  const s = await financeQuery("statement", { id: question!.statementId });
  const until = (day: string) => s.rows.filter((r) => r.date <= day).reduce((n, r) => n + (r.direction === "in" ? 1 : -1) * cents(r.amount), cents(s.opening!));
  expect(until(question!.date)).toBe(cents(question!.statement));
  expect(until(s.end)).toBe(cents(s.closing!));
  await financeAction("use_statement_balance", { accountId: 4 });
  expect((await accountOf(4)).balance).toBe(s.closing);
});

// ── Totals equal the rows ────────────────────────────────────────────────────

/** Every number of the overview is the sum of the rows its click opens. */
async function numbersMatchRows() {
  for (const currency of (await overview()).currencies) {
    for (const month of (await overview()).months) {
      const o = await financeQuery("overview", { month, currency });
      const shown = { currency, from: `${month}-01`, to: lastDay(month) };
      const net = (rows: Tx[]) => rows.reduce((n, t) => n + (t.direction === "in" ? 1 : -1) * cents(t.amount), 0);
      const behind = async (f: TxFilter) => net((await all({ ...shown, ...f })).rows);
      expect(await behind({ counts: "income" })).toBe(cents(o.income));
      expect(-(await behind({ counts: "spending" })) + 0).toBe(cents(o.spent));
      expect(await behind({ counts: "both" })).toBe(cents(o.net));
      // The chart ends with the last month, not with the open one.
      expect(o.byMonth.find((m) => m.month === month)).toEqual({ month, income: o.income, spent: o.spent });
      for (const c of o.categories) expect(-(await behind({ counts: "spending", categories: [c.category] })) + 0).toBe(cents(c.amount));
      if (o.others) expect(-(await behind({ counts: "spending", categories: o.others.categories })) + 0).toBe(cents(o.others.amount));
      expect([...o.categories, ...(o.others ? [o.others] : [])].reduce((n, c) => n + cents(c.amount), 0)).toBe(cents(o.spent));
    }
  }
  const { rows, total } = await all({ categories: [null], counts: "both" });
  expect((await overview()).uncategorized).toBe(total);
  const { shops } = await financeQuery("rules", {});
  expect(shops.reduce((n, s) => n + s.count, 0)).toBe(rows.length);
  for (const s of (await overview()).subscriptions) expect((await all({ text: s.shop, min: s.min, max: s.max })).total).toBeGreaterThanOrEqual(3);
}

test("every number is the sum of the rows its click opens, also after changes", async () => {
  await numbersMatchRows();
  await financeAction("set_category", { ids: [(await one("interest")).id], category: "Fees" });
  await financeAction("confirm_matches", { ids: [1, 2] });
  await financeAction("link_transfer", { id: (await one("flea market")).id, outside: true });
  await importStatement(file("june.pdf"));
  await numbersMatchRows();
});

test("total and sums are for all found rows, a part is newest first", async () => {
  const everything = await all();
  const part = await financeQuery("transactions", { filter: {}, offset: 5, limit: 10 });
  expect(part.rows).toEqual(everything.rows.slice(5, 15));
  expect(part.total).toBe(everything.rows.length);
  expect(part.sums).toEqual(everything.sums);
  const order = everything.rows.map((t) => `${t.date} ${`${t.id}`.padStart(6, "0")}`);
  expect(order).toEqual([...order].sort().reverse());
  for (const s of everything.sums)
    for (const d of ["in", "out"] as const)
      expect(cents(s[d])).toBe(everything.rows.filter((t) => t.currency === s.currency && t.direction === d).reduce((n, t) => n + cents(t.amount), 0));
});

test("each part of a filter leaves out what doesn't fit", async () => {
  const cases: [TxFilter, (t: Tx) => boolean][] = [
    [{ text: "CLOUDBOX" }, (t) => t.name === "CLOUDBOX"],
    [{ text: "check-up" }, (t) => t.note === "Check-up"],
    [{ text: "12.00" }, (t) => t.amount === 12],
    [{ from: "2026-12-05", to: "2026-12-06" }, (t) => t.date === "2026-12-05" || t.date === "2026-12-06"],
    [{ accountIds: [2, 5] }, (t) => t.accountId === 2 || t.accountId === 5],
    [{ categories: ["Fun", null] }, (t) => t.category === "Fun" || t.category === null],
    [{ kind: "transfer" }, (t) => t.kind === "transfer"],
    [{ kind: "in" }, (t) => t.direction === "in" && t.kind !== "transfer"],
    [{ kind: "out" }, (t) => t.direction === "out" && t.kind !== "transfer"],
    [{ min: 45, max: 60 }, (t) => t.amount >= 45 && t.amount <= 60],
    [{ statementId: 7 }, (t) => t.statement?.id === 7],
    [{ excluded: true }, (t) => t.excluded !== null],
    [{ excluded: false, currency: "EUR" }, (t) => t.excluded === null && t.currency === "EUR"],
  ];
  const { rows } = await all();
  for (const [filter, fits] of cases) {
    const wanted = rows.filter(fits);
    expect(wanted.length, JSON.stringify(filter)).toBeGreaterThan(0);
    expect((await all(filter)).rows, JSON.stringify(filter)).toEqual(wanted);
  }
});

test("a day that doesn't exist is refused everywhere", async () => {
  const wrong = "2026-11-31";
  const row = { date: wrong, description: "Tea", amount: 2, direction: "out" as const };
  const tries = [
    all({ from: wrong }), all({ to: "2026-02-30" }), all({ to: "December" }),
    financeQuery("overview", { month: "2026-13" }), financeQuery("budgets", { month: "2026-00" }), financeQuery("accounts", { on: wrong }),
    financeAction("add_transaction", { accountId: 1, direction: "out", name: "Tea", amount: 2, date: wrong }),
    financeAction("update_transaction", { id: 1, set: { date: wrong } }),
    financeAction("save_account", { name: "New", type: "cash", currency: "USD", balance: { amount: 1, date: wrong } }),
    financeAction("save_goal", { name: "Trip", kind: "savings", accountId: 5, target: 10, targetDate: wrong }),
    financeAction("fix_statement_row", { id: 902, date: wrong }),
    financeAction("add_statement_row", { id: 11, after: null, ...row }),
  ];
  for (const t of tries) expect(await refused(t)).toContain("is not a date");
  expect((await all({ from: "2026-11-01", to: "2026-11-30" })).total).toBe((await financeQuery("overview", { month: "2026-11" })).count + 1); // and one in EUR
});

// ── Payments ─────────────────────────────────────────────────────────────────

test("a transfer is two rows that count nowhere, whichever way it was made", async () => {
  const before = await overview();
  const { id } = await financeAction("add_transaction", { accountId: 1, direction: "out", name: "Move", amount: 40, date: "2026-12-19" });
  await financeAction("link_transfer", { id, accountId: 2 });
  let sides = (await all({ text: "move" })).rows;
  expect(sides.map((t) => [t.kind, t.direction, t.transfer!.otherAccount]).sort()).toEqual([["transfer", "in", "Everyday"], ["transfer", "out", "Rainy day"]]);
  expect(sides.map((t) => t.transfer!.otherId)).toEqual([sides[1].id, sides[0].id]);
  expect((await overview()).spent).toBe(before.spent);
  expect(await refused(financeAction("update_transaction", { id, set: { amount: 41 } }))).toContain("Unlink");

  await financeAction("unlink_transfer", { id });
  expect((await overview()).spent).toBe(before.spent + 40);
  await financeAction("link_transfer", { id, otherId: sides.find((t) => t.id !== id)!.id });
  expect((await overview()).spent).toBe(before.spent);
  expect(await financeAction("delete_transactions", { ids: [id] })).toMatchObject({ count: 2 });
  sides = (await all({ text: "move" })).rows;
  expect(sides).toEqual([]);

  // Another currency needs the amount that arrived. Nothing is left behind by the refusal.
  const { id: abroad } = await financeAction("add_transaction", { accountId: 1, direction: "out", name: "Abroad", amount: 11, date: "2026-12-19" });
  const rows = (await all()).total;
  expect(await refused(financeAction("link_transfer", { id: abroad, accountId: 4 }))).toContain("How much arrived");
  expect((await all()).total).toBe(rows);
  await financeAction("link_transfer", { id: abroad, accountId: 4, otherAmount: 10 });
  expect((await all({ text: "abroad", currency: "EUR" })).rows[0].amount).toBe(10);
});

test("a transfer to an account that only has a balance adds the other side there, and back", async () => {
  const { id: deposit } = await financeAction("save_account", { name: "Pune deposit", type: "investment", currency: "INR" });
  expect((await overview()).currencies).not.toContain("INR");
  expect((await overview()).totals.map((t) => t.currency)).toContain("INR");
  const { id } = await financeAction("add_transaction", { accountId: 1, direction: "out", name: "To Pune", amount: 40, date: "2026-12-19" });
  const rows = (await all()).total;
  expect(await refused(financeAction("link_transfer", { id, accountId: deposit }))).toContain("How much arrived");
  const done = await financeAction("link_transfer", { id, accountId: deposit, otherAmount: 3000 });
  expect(done.deposit).toEqual({ id: deposit, name: "Pune deposit", currency: "INR", balance: null, coveredBy: null });
  expect((await all()).total).toBe(rows + 1);
  expect(await accountOf(deposit)).toMatchObject({ balance: 0, balanceDate: null, asOf: null, transfers: 1 });
  // Its row is no month of its own currency.
  expect((await financeQuery("overview", { currency: "INR" })).latestMonth).toBeNull();
  expect(await financeAction("unlink_transfer", { id })).toMatchObject({ removedFrom: { id: deposit, name: "Pune deposit" } });
  expect((await all()).total).toBe(rows);
  expect(await one("to pune")).toMatchObject({ kind: "expense", excluded: null });
});

test("money in lowers spending only with a spending category, and a card payment only by the user's choice", async () => {
  const interest = await one("interest");
  await financeAction("set_category", { ids: [interest.id], category: "Fees" });
  expect((await one("interest")).kind).toBe("refund");

  await financeAction("save_rule", { contains: "payment received", category: "Shopping", alsoOlder: true });
  expect(await one("payment received")).toMatchObject({ kind: "payment", category: null });
  await financeAction("set_category", { ids: [(await one("payment received")).id], category: "Shopping" });
  expect((await one("payment received")).kind).toBe("refund");
});

test("a rule is offered after a choice, and never changes what the user chose", async () => {
  const kiosks = (await all({ text: "corner kiosk" })).rows;
  const { offer } = await financeAction("set_category", { ids: [kiosks[0].id], category: "Fun" });
  expect(offer).toEqual({ shop: "corner kiosk", name: "Corner kiosk", more: 1 });
  const first = await financeAction("save_rule", { contains: offer!.shop, category: "Other", alsoOlder: false });
  expect(first.older).toBe(1);
  expect((await all({ text: "corner kiosk", categories: [null] })).total).toBe(1);
  // The same text again: the same rule.
  const second = await financeAction("save_rule", { contains: "Corner Kiosk", category: "Other", alsoOlder: true });
  expect(second.id).toBe(first.id);
  expect((await all({ text: "corner kiosk" })).rows.map((t) => [t.category, t.categoryBy]).sort()).toEqual([["Fun", "user"], ["Other", "rule"]]);

  // The longest text wins.
  await financeAction("save_rule", { contains: "green basket express", category: "Eating out", alsoOlder: false });
  const { id } = await financeAction("add_transaction", { accountId: 1, direction: "out", name: "Green Basket Express 9", amount: 3, date: TODAY });
  expect((await all()).rows.find((t) => t.id === id)).toMatchObject({ category: "Eating out", categoryBy: "rule" });
});

test("of two rules of equal length the older one wins, also for older payments", async () => {
  await financeAction("save_rule", { contains: "corner", category: "Fun", alsoOlder: false });
  expect(await financeAction("save_rule", { contains: "kiosk ", category: "Fees", alsoOlder: false })).toMatchObject({ older: 0 }); // shorter
  expect(await financeAction("save_rule", { contains: "r kios", category: "Gifts", alsoOlder: true })).toMatchObject({ older: 0 });
  expect((await all({ text: "corner kiosk", categories: [null] })).total).toBe(2);
  // Changing the older rule: it still wins.
  expect(await financeAction("save_rule", { contains: "corner", category: "Other", alsoOlder: true })).toMatchObject({ older: 2 });
});

test("a payment knows its shop, and a name of digits only is one too", async () => {
  expect((await one("corner kiosk 77")).shop).toBe("corner kiosk");
  const { id } = await financeAction("add_transaction", { accountId: 1, direction: "out", name: " 0312 ", amount: 5, date: TODAY });
  const { shops } = await financeQuery("rules", {});
  expect(shops.find((s) => s.count === 1 && s.sums[0].out === 5)).toMatchObject({ shop: "0312" });
  await financeAction("save_rule", { contains: "0312", category: "Fees", alsoOlder: true });
  expect((await all()).rows.find((t) => t.id === id)).toMatchObject({ shop: "0312", category: "Fees" });
});

test("two entries become one with what the user typed, and nothing gets lost", async () => {
  // The first is typed: its category stays.
  await financeAction("confirm_matches", { ids: [1] });
  expect(await one("green basket")).toMatchObject({ category: "Groceries" });
  // The first has no category, the second one has.
  await importStatement(file("overlap.csv"));
  const pair = (await financeQuery("reviews", {})).matches.find((m) => m.second.name === "KIOSK AT THE CORNER")!;
  await financeAction("set_category", { ids: [pair.second.id], category: "Fun" });
  await financeAction("confirm_matches", { ids: [pair.id] });
  expect((await all()).rows.find((t) => t.id === pair.first.id)).toMatchObject({ name: "CORNER KIOSK 77", category: "Fun", categoryBy: "user", source: "import" });
});

test("categories: rename, merge and delete take payments, rules and budgets along", async () => {
  const id = async (name: string) => (await financeQuery("categories", {})).categories.find((c) => c.name === name)!.id;
  await financeAction("save_category", { id: await id("Groceries"), name: "Food" });
  const food = (await financeQuery("categories", {})).categories.find((c) => c.name === "Food")!;
  expect(food).toMatchObject({ budgets: 1, rules: 1 });
  expect((await all({ categories: ["Food"] })).total).toBe(food.count);

  await financeAction("merge_category", { id: food.id, intoId: await id("Eating out") });
  expect((await all({ categories: ["Eating out"] })).total).toBeGreaterThan(food.count);
  expect((await financeQuery("budgets", { month: "2026-12" })).budgets.filter((b) => b.category === "Eating out")).toMatchObject([{ limit: 45 }]);
  expect(await refused(financeAction("merge_category", { id: await id("Fun"), intoId: await id("Salary") }))).toContain("same type");

  await financeAction("delete_category", { id: await id("Eating out") });
  expect((await all({ text: "green basket" })).rows.every((t) => t.category === null && t.categoryBy === null)).toBe(true);
  expect((await financeQuery("rules", {})).rules.some((r) => r.contains === "green basket")).toBe(false);
  await numbersMatchRows();
});

// ── Accounts and plans ───────────────────────────────────────────────────────

test("a balance moves with later payments, not with earlier ones", async () => {
  const add = (date: string) => financeAction("add_transaction", { accountId: 5, direction: "out", name: "Cash", amount: 10, date });
  expect(await add("2026-12-01")).toMatchObject({ beforeBalance: false }); // no known balance yet
  await financeAction("undo", { ids: [1] });
  await financeAction("save_account", { id: 5, name: "Wallet", type: "cash", currency: "USD", balance: { amount: 100, date: TODAY } });
  expect(await accountOf(5)).toMatchObject({ balance: 100, balanceDate: TODAY });
  expect(await add("2026-12-18")).toMatchObject({ beforeBalance: true });
  expect((await accountOf(5)).balance).toBe(100);
  expect(await add(TODAY)).toMatchObject({ beforeBalance: false });
  expect((await accountOf(5)).balance).toBe(90);
  expect(await add("2026-12-31")).toMatchObject({ beforeBalance: false }); // later than today
  expect((await accountOf(5)).balance).toBe(90);
  const { accounts } = await financeQuery("accounts", { on: "2026-12-17" });
  expect(accounts.find((a) => a.id === 5)!.balance).toBe(113.2); // before the 3.20 and the 10 on the 18th
});

test("a balance question is answered either way", async () => {
  const { question } = await accountOf(4);
  await financeAction("dismiss", { kind: "balance", key: question!.key });
  expect(await accountOf(4)).toMatchObject({ question: null, balance: 468 });
  await financeAction("undo", { ids: [1] });
  await financeAction("use_statement_balance", { accountId: 4 });
  expect(await accountOf(4)).toMatchObject({ question: null, balance: 448 });
});

test("an account in use is closed, not deleted, and still counts", async () => {
  const { totals } = await financeQuery("accounts", {});
  expect(await refused(financeAction("delete_account", { id: 1 }))).toContain("Close it");
  await financeAction("close_account", { id: 1 });
  const after = await financeQuery("accounts", {});
  expect(after.accounts.at(-1)).toMatchObject({ id: 1, closed: true });
  expect(after.totals).toEqual(totals);
  await financeAction("reopen_account", { id: 1 });
  const { id } = await financeAction("save_account", { name: "Spare", type: "cash", currency: "USD" });
  await financeAction("delete_account", { id });
  expect((await financeQuery("accounts", {})).accounts).toHaveLength(5);
});

test("an account with only a held statement is in use and keeps its currency", async () => {
  const spare = { name: "Spare", type: "checking" as const };
  const { id } = await financeAction("save_account", { ...spare, currency: "USD" });
  await financeAction("save_account", { id, ...spare, currency: "EUR" });
  await importStatement(file("broken.csv", { accountId: id }));
  expect((await accountOf(id)).inUse).toBe(true);
  expect(await refused(financeAction("save_account", { id, ...spare, currency: "USD" }))).toContain("in use");
  expect(await refused(financeAction("delete_account", { id }))).toContain("in use");
});

test("left to spend: only with an income, up-to-date accounts, this month and the main currency", async () => {
  const left = async (args: FinanceQueries["overview"]["args"] = {}) => (await financeQuery("overview", args)).leftToSpend;
  expect(await left({ month: "2026-11" })).toBeNull();
  expect(await left({ currency: "EUR" })).toBeNull();
  // Rent was paid on the 1st. Its next date is the 31st, but it isn't due again this month.
  const rent = (await overview()).subscriptions.find((s) => s.shop === "oak street rent")!;
  expect([rent.lastDate, rent.nextDate]).toEqual(["2026-12-01", "2026-12-31"]);
  expect(await left()).toMatchObject({ subscriptions: 12.98 });
  await financeAction("dismiss", { kind: "bill", key: `${(await one("harbor dental")).id}` });
  expect(await left()).toMatchObject({ subscriptions: 152.98 }); // last on 26 November
  await financeAction("undo", { ids: [1] });
  // A subscription in a category with a budget isn't subtracted twice.
  await financeAction("save_budget", { category: "Other", currency: "USD", limit: 12.98 });
  expect(await left()).toMatchObject({ state: "ok", amount: 876.72, subscriptions: 0 });
  await financeAction("save_account", { name: "New bank", type: "checking", currency: "USD" });
  expect(await left()).toEqual({ state: "old_data" });
  await financeAction("save_money_settings", { monthlyIncome: null });
  expect(await left()).toEqual({ state: "no_income" });
  // Another main currency clears income and rates.
  await financeAction("save_money_settings", { monthlyIncome: 100 });
  await financeAction("save_money_settings", { currency: "EUR" });
  expect(await financeQuery("money_settings", {})).toEqual({ currency: "EUR", monthlyIncome: null });
  expect((await financeQuery("accounts", {})).combined).toBeNull();
});

test("budgets, goals, rates, gaps and subscriptions are changed one at a time", async () => {
  await financeAction("save_budget", { category: "Fun", currency: "USD", limit: 10 });
  const { budgets } = await financeQuery("budgets", { month: "2026-12" });
  expect(budgets).toHaveLength(5);
  expect(budgets.find((b) => b.category === "Fun")).toMatchObject({ limit: 10, spent: 12, left: -2 });
  await financeAction("delete_budget", { id: budgets[0].id });
  expect((await financeQuery("budgets", { month: "2026-12" })).budgets).toHaveLength(4);

  const goal = { name: "Trip", kind: "savings" as const, target: 100, targetDate: null };
  expect(await refused(financeAction("save_goal", { ...goal, accountId: 2 }))).toContain("already has a goal");
  await financeAction("save_goal", { ...goal, accountId: 5 });
  expect((await financeQuery("goals", {})).goals.at(-1)).toMatchObject({ account: "Wallet", reached: null, monthly: null, problem: null }); // no balance typed for it

  await financeAction("save_rate", { from: "EUR", rate: null });
  expect((await overview()).combined).toBeNull();
  const { gaps } = (await financeQuery("accounts", {})).quality;
  await financeAction("dismiss", { kind: "gap", key: gaps[0].key });
  expect((await financeQuery("accounts", {})).quality.gaps).toEqual([]);

  await financeAction("dismiss", { kind: "recurring", key: "cloudbox:9.99" });
  const bill = { kind: "bill" as const, key: `${(await one("train pass")).id}` };
  expect((await financeAction("dismiss", bill)).change).not.toBeNull();
  // Twice, or for one that was found: there is still only one.
  expect((await financeAction("dismiss", bill)).change).toBeNull();
  expect((await financeAction("dismiss", { kind: "bill", key: `${(await one("city power")).id}` })).change).toBeNull();
  const { subscriptions, totals } = await financeQuery("subscriptions", {});
  expect(subscriptions.map((s) => s.id).sort()).toEqual(["city power:64.2", "cloudbox:2.99", "filmhouse:12", "oak street rent:900", "train pass:45"]);
  expect(totals).toEqual([{ currency: "USD", amount: 1032.59 }]);
});

// ── Statements ───────────────────────────────────────────────────────────────

test("a file is refused, asks, or is read, by its name", async () => {
  const problem = async (name: string, more = {}) => (await previewStatement(file(name, more))).problem?.code;
  expect(await problem("scan.pdf")).toBe("no_text");
  expect(await problem("locked.pdf")).toBe("password_needed");
  expect(await problem("locked.pdf", { password: "secret" })).toBeUndefined();
  const read = async (name: string, more = {}) => {
    const p = await previewStatement(file(name, more));
    if (p.problem) throw p.problem.text;
    return p;
  };
  const answers = {
    unclear: { dayFirst: true }, amounts: { columns: { amount: 2 } }, foreign: { otherCurrency: "skip" }, totals: { totalRows: "skip" },
    refunded: { takenBack: "skip" }, unsigned: { unsignedIs: "out" }, thousands: { decimal: "." },
  };
  for (const [name, choices] of Object.entries(answers)) {
    const asked = await read(`${name}.csv`);
    expect(asked.asks, name).toHaveLength(1);
    expect(asked.result, name).toBeNull();
    expect((await read(`${name}.csv`, { choices })).result, name).not.toBeNull();
  }
  expect(await read("known.csv", { accountId: null })).toMatchObject({ asks: ["account"], suggestedAccountId: 1, layoutId: 1 });
  expect((await read("pending.csv")).result!.pending).toBe(3);
  expect((await read("nobalance.csv")).result!.status).toBe("unverified");
  expect((await read("nobalance.csv", { balances: { opening: 1000, closing: 903.8 } })).result!.status).toBe("verified");
  expect((await read("nobalance.csv", { balances: { opening: 1000, closing: 900 } })).result!.status).toBe("held");
});

test("positions count every row of the file, whatever is left out", async () => {
  const name = "pending-foreign-nobalance.csv"; // 3 pending, 1 foreign, then the rows of the 18th and 19th
  await financeAction("save_account", { id: 5, name: "Wallet", type: "cash", currency: "USD", balance: { amount: 100, date: "2026-12-19" } });
  const choices = { otherCurrency: "skip" as const };
  const asked = await previewStatement(file(name, { accountId: 5, choices }));
  if (asked.problem) throw asked.problem.text;
  expect(asked.asks).toEqual(["afterBalance"]);
  expect(asked.sameDay).toMatchObject({ balance: 100, rows: [{ position: 5, description: "HARBOR DENTAL" }, { position: 6, description: "STREET PIANO" }] });
  const done = await importStatement(file(name, { accountId: 5, choices: { ...choices, afterBalance: [6] } }));
  if (done.problem) throw done.problem.text;
  expect(done.result).toMatchObject({ pending: 3, beforeBalance: 2 });
  expect(done.result!.rows.map((r) => r.description)).toEqual(["GREEN BASKET 1812", "HARBOR DENTAL", "STREET PIANO"]);
  expect((await accountOf(5)).balance).toBe(95); // only the 5.00 of the piano
});

test("a row without a direction holds the statement until it is answered", async () => {
  const answer = await importStatement(file("nodirection.csv"));
  if (answer.problem || !answer.imported) throw "not imported";
  const id = answer.imported.statementId;
  expect(answer.imported).toMatchObject({ status: "held", added: 0 });
  const s = await financeQuery("statement", { id });
  expect(s.break).toEqual({ row: 1, rowId: s.rows[1].id, line: 3, expected: null, printed: null });
  // Not even with "accept".
  expect(await refused(financeAction("finish_statement", { id, accept: true }))).toContain("came in or went out");
  const { statement } = await financeAction("fix_statement_row", { id: s.rows[1].id, direction: "out" });
  expect(statement).toMatchObject({ check: "verified", break: null });
  expect(await financeAction("finish_statement", { id, accept: false })).toMatchObject({ status: "verified", added: 3 });
});

test("an import says what it did, and undo takes it back", async () => {
  const before = await all();
  const answer = await importStatement(file("overlap.csv"));
  if (answer.problem || !answer.imported) throw "not imported";
  expect(answer.imported).toMatchObject({ status: "verified", added: 1, alreadyThere: 1, categorized: 0, toReview: 1 });
  expect((await all()).total).toBe(before.total + 1);
  expect(await previewStatement(file("overlap.csv"))).toMatchObject({ problem: { code: "already_imported" } });
  expect((await financeQuery("statement", { id: answer.imported.statementId })).removal).toEqual({ removed: 1, edited: 0, stay: 1 });
  expect((await financeQuery("changes", {})).changes[0]).toMatchObject({ import: true, count: 2 });
  await financeAction("undo", { ids: [answer.imported.change!] });
  expect(await all()).toEqual(before);
});

test("removing a statement keeps what is also elsewhere", async () => {
  const { imported } = (await importStatement(file("overlap.csv"))) as any;
  const pair = (await financeQuery("reviews", {})).matches.find((m) => m.second.name === "KIOSK AT THE CORNER")!;
  await financeAction("confirm_matches", { ids: [1, pair.id] });
  // One was typed by hand and is now merged, two are in the new file too.
  expect((await financeQuery("statement", { id: 4 })).removal!.stay).toBe(3);
  await financeAction("remove_statement", { id: 4 });
  const left = (await all({ from: "2026-12-04", accountIds: [1] })).rows;
  expect(left.map((t) => [t.name, t.source, t.statement?.id])).toEqual([
    ["CORNER KIOSK 77", "import", imported.statementId],
    ["GREEN BASKET 1212", "import", imported.statementId],
    ["Green Basket", "manual", undefined],
  ]);
  // The other side of a transfer stays and counts again.
  expect((await all({ text: "to savings", from: "2026-12-01" })).rows).toMatchObject([{ accountId: 2, kind: "income" }]);
});

test("a held statement counts only after it adds up or is accepted", async () => {
  const before = (await all()).total;
  expect(await refused(financeAction("finish_statement", { id: 11, accept: false }))).toContain("doesn't add up");
  const { statement } = await financeAction("fix_statement_row", { id: 902, amount: 58.1 });
  expect(statement).toMatchObject({ check: "verified", break: null, status: "held" });
  expect(statement.rows[1]).toMatchObject({ changed: true, printed: { amount: 53.1 } });
  expect(await financeAction("finish_statement", { id: 11, accept: false })).toMatchObject({ status: "verified", added: 3, categorized: 2 });
  expect((await all()).total).toBe(before + 3);
  expect((await overview()).quality.heldStatements).toBe(0);
});

test("a first start: the statement brings the balance", async () => {
  reset(true);
  expect(await financeQuery("money_settings", {})).toEqual({ currency: null, monthlyIncome: null });
  expect(await overview()).toMatchObject({ accounts: [], months: ["2026-12"], latestMonth: null, spent: 0, others: null });
  await financeAction("save_money_settings", { currency: "EUR" });
  const { id } = await financeAction("save_account", { name: "My bank", type: "checking", currency: "EUR" });
  expect(await accountOf(id)).toMatchObject({ balance: 0, balanceDate: null, inUse: false });
  await importStatement(file("june.pdf", { accountId: id }));
  expect(await accountOf(id)).toMatchObject({ balance: 903.8, balanceDate: "2026-12-17", inUse: true });
  expect((await financeQuery("rules", {})).shops.map((s) => s.shop)).toEqual(["harbor dental", "green basket", "street piano"]);
  await numbersMatchRows();
});

// ── Undo ─────────────────────────────────────────────────────────────────────

test("each action can be undone and leaves everything as it was", async () => {
  const questions = names.filter((n) => n !== "changes").map((n) => [n, JSON.parse(readFileSync(`${DIR}/${n}.json`, "utf8")).args] as const);
  // A discarded statement answers with an error.
  const everything = () => Promise.all(questions.map(([n, args]) => financeQuery(n, args).catch((e) => e)));
  const before = await everything();
  // `remove_typed` needs a question about a typed payment: finance-balance-check.spec.ts undoes it.
  const kiosk = (await one("corner kiosk")).id;
  const examples: { [K in Exclude<keyof FinanceActions, "undo" | "reopen_account" | "delete_account" | "forget_layout" | "confirm_statement_row" | "confirm_statement_balance" | "remove_typed">]: FinanceActions[K] } = {
    add_transaction: { accountId: 1, direction: "out", name: "Tea", amount: 2, date: TODAY },
    update_transaction: { id: kiosk, set: { name: "Kiosk", amount: 4 } },
    delete_transactions: { ids: [kiosk] },
    set_category: { ids: [kiosk], category: "Fun" },
    set_excluded: { ids: [kiosk], value: "other" },
    link_transfer: { id: kiosk, accountId: 1 },
    unlink_transfer: { id: (await one("to savings")).id },
    save_account: { name: "New", type: "cash", currency: "USD" },
    close_account: { id: 1 },
    use_statement_balance: { accountId: 4 },
    save_rate: { from: "EUR", rate: 2 },
    save_budget: { category: "Home", currency: "USD", limit: 900 },
    delete_budget: { id: 1 },
    save_goal: { name: "Trip", kind: "savings", accountId: 1, target: 10, targetDate: null },
    delete_goal: { id: 1 },
    save_category: { name: "Pets", type: "expense" },
    merge_category: { id: 1, intoId: 2 },
    delete_category: { id: 1 },
    save_rule: { contains: "kiosk", category: "Fun", alsoOlder: true },
    delete_rule: { id: 1 },
    remove_statement: { id: 4 },
    mark_checked: { id: 8 },
    dismiss: { kind: "gap", key: "4:2026-10-31:2026-12-01" },
    fix_statement_row: { id: 902, ignored: true },
    add_statement_row: { id: 11, after: null, date: "2026-08-01", description: "Tea", amount: 2, direction: "out" },
    finish_statement: { id: 11, accept: true },
    discard_statement: { id: 11 },
    confirm_matches: { ids: [1] },
    reject_matches: { ids: [1] },
    save_money_settings: { monthlyIncome: 1 },
  };
  for (const [name, args] of Object.entries(examples)) {
    const { change } = await financeAction(name as "delete_goal", args as { id: number });
    expect(change, name).not.toBeNull();
    expect(await everything(), name).not.toEqual(before);
    expect(await financeAction("undo", { ids: [change!] }), name).toEqual({ change: null, blockedBy: [] });
    expect(await everything(), name).toEqual(before);
  }
  expect((await financeQuery("changes", {})).changes).toEqual([]);
});

test("undo names a later change that is in the way, and takes both", async () => {
  const a = await financeAction("save_budget", { category: "Home", currency: "USD", limit: 900 });
  const b = await financeAction("save_budget", { category: "Home", currency: "USD", limit: 950 });
  const { blockedBy } = await financeAction("undo", { ids: [a.change!] });
  expect(blockedBy.map((c) => c.id)).toEqual([b.change]);
  expect((await financeQuery("changes", {})).changes).toHaveLength(2);
  expect((await financeAction("undo", { ids: [a.change!, b.change!] })).blockedBy).toEqual([]);
  expect((await financeQuery("budgets", { month: "2026-12" })).budgets).toHaveLength(5);
  // Nothing changed, so there is nothing to undo.
  expect((await financeAction("set_excluded", { ids: [], value: "other" })).change).toBeNull();
});

test("the side where a transfer arrives says from, unless the name isn't zanto's", async () => {
  const sides = async (name: string, direction: "out" | "in") => {
    const { id } = await financeAction("add_transaction", { accountId: 1, direction, name, amount: 40, date: "2026-12-19" });
    await financeAction("link_transfer", { id, accountId: 2 });
    const rows = (await all({ kind: "transfer" })).rows.filter((t) => t.id === id || t.transfer?.otherId === id);
    const names = rows.map((t) => [t.accountId, t.name]).sort((a, b) => Number(a[0]) - Number(b[0]));
    await financeAction("delete_transactions", { ids: [id] });
    return names.map((n) => n[1]);
  };
  expect(await sides("Transfer to Rainy day", "out")).toEqual(["Transfer to Rainy day", "Transfer from Everyday"]);
  expect(await sides("Transfer from Rainy day", "in")).toEqual(["Transfer from Rainy day", "Transfer to Everyday"]);
  expect(await sides("ATM WITHDRAWAL 1234", "out")).toEqual(["ATM WITHDRAWAL 1234", "ATM WITHDRAWAL 1234"]);
});

// The rules of accounts that only have a balance, as Rust has them (tests/balances.rs).

const pune = async () => {
  const balance = { amount: 200_000, date: "2026-12-19" };
  return (await financeAction("save_account", { name: "Pune deposit", type: "investment", currency: "INR", balance })).id;
};

test("an account with only a balance refuses payments and files", async () => {
  const id = await pune();
  const rows = (await all()).total;
  const no = "Pune deposit only has a balance. Type a new one instead.";
  const fee = { accountId: id, direction: "out" as const, name: "Fee", amount: 1, date: "2026-12-19" };
  expect(await refused(financeAction("add_transaction", fee))).toBe(no);
  const bakery = (await all()).rows.find((t) => !t.transfer)!;
  expect(await refused(financeAction("update_transaction", { id: bakery.id, set: { accountId: id } }))).toBe(no);
  expect(await refused(previewStatement(file("june.pdf", { accountId: id })))).toBe(no);
  expect(await refused(importStatement(file("june.pdf", { accountId: id })))).toBe(no);
  expect((await all()).total).toBe(rows);

  const other = (await financeAction("save_account", { name: "Shares", type: "investment", currency: "INR" })).id;
  // No action puts a payment into one, so there is none to move from one to the other here.
  expect(await refused(financeAction("save_account", { id: other, name: "Shares", type: "savings", currency: "INR" })))
    .toBe("The kind can't change to or from a deposit or investment.");
  expect(await refused(financeAction("save_account", { id: 1, name: "Everyday", type: "investment", currency: "USD" })))
    .toBe("The kind can't change to or from a deposit or investment.");
  expect(await refused(financeAction("save_account", { id, name: "Pune deposit", type: "investment", currency: "EUR" })))
    .toBe("The currency can't change, because a balance is typed in it.");
});

test("typed balances are kept per day, age after 35 days, and closing adds 0", async () => {
  const id = await pune();
  const type = (amount: number, date: string) => financeAction("save_account", { id, name: "Pune deposit", type: "investment", currency: "INR", balance: { amount, date } });
  const on = async (day?: string) => (await financeQuery("accounts", { ...(day && { on: day }) })).accounts.find((a) => a.id === id)!;
  await type(100, "2026-11-14");
  expect(await on()).toMatchObject({ balance: 200_000, balanceDate: "2026-12-19", asOf: "2026-12-19", balanceOld: false, inUse: false });
  expect(await on("2026-12-18")).toMatchObject({ balance: 100, balanceDate: "2026-11-14", balanceOld: false });
  expect(await on("2026-11-13")).toMatchObject({ balance: 0, balanceDate: null, asOf: null, balanceOld: false });
  await financeAction("delete_account", { id: (await financeAction("save_account", { name: "Gone", type: "investment", currency: "INR" })).id });
  // 36 days before 20 December.
  await type(300, "2026-11-14");
  const old = (await financeAction("save_account", { name: "Old", type: "investment", currency: "INR", balance: { amount: 5, date: "2026-11-14" } })).id;
  expect(await accountOf(old)).toMatchObject({ balanceOld: true });
  await financeAction("save_account", { id: old, name: "Old", type: "investment", currency: "INR", balance: { amount: 6, date: "2026-11-15" } });
  expect(await accountOf(old)).toMatchObject({ balanceOld: false, balance: 6 });

  const { change } = await financeAction("close_account", { id });
  expect(await on()).toMatchObject({ balance: 0, balanceDate: "2026-12-20", closed: true, balanceOld: false });
  await financeAction("undo", { ids: [change!] });
  expect(await on()).toMatchObject({ balance: 200_000, balanceDate: "2026-12-19", closed: false });
});

test("a goal on an unknown balance has no numbers of progress; a true 0 has", async () => {
  for (const type of ["checking", "investment"] as const) {
    reset();
    const account = { name: "Nest egg", type, currency: "USD" };
    const { id } = await financeAction("save_account", account);
    await financeAction("save_goal", { name: "Trip", kind: "savings", accountId: id, target: 100, targetDate: "2027-06-30" });
    const goal = async () => (await financeQuery("goals", {})).goals.at(-1)!;
    expect(await goal()).toMatchObject({ reached: null, rest: null, monthly: null, problem: null });
    await financeAction("save_account", { ...account, id, balance: { amount: 0, date: TODAY } });
    expect(await goal()).toMatchObject({ reached: 0, rest: 100 });
    expect((await goal()).monthly).not.toBeNull();
  }
});

test("totals keep the decimals of their currency", async () => {
  reset(true);
  const add = async (name: string, currency: string, amount: number) =>
    financeAction("save_account", { name, type: "investment", currency, balance: { amount, date: TODAY } });
  await add("Yen", "JPY", 1000);
  await add("One", "KWD", 1.234);
  await add("Two", "KWD", 0.001);
  await financeAction("save_rate", { from: "KWD", rate: 487.31 });
  const { totals, combined } = await financeQuery("accounts", {});
  expect(totals).toEqual([{ currency: "JPY", amount: 1000 }, { currency: "KWD", amount: 1.235 }]);
  expect(combined).toEqual({ currency: "JPY", amount: 1602 });
});
