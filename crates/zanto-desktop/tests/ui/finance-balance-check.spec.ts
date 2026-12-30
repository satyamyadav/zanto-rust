import { test, expect, type Page } from "@playwright/test";
import { bar, button, choose, file, go, group, start, tab, title, toast } from "./finance";

// Spec 14: payments the user typed that a checked statement has differently, or not at all.

const TWIN = "Is this the same payment? The statement has it differently.";
const MISSING = "You typed this, but your statement doesn't have it.";

const act = <T = any>(page: Page, name: string, args: object) =>
  page.evaluate(([name, args]) => (window as any).app.ipc.financeAction(name, args), [name, args] as const) as Promise<T>;
const ask = <T = any>(page: Page, name: string, args: object = {}) =>
  page.evaluate(([name, args]) => (window as any).app.ipc.financeQuery(name, args), [name, args] as const) as Promise<T>;

async function account(page: Page, name: string, type = "checking", balance: number | null = 5000) {
  const set = { name, type, currency: "USD", ...(balance !== null && { balance: { amount: balance, date: "2026-10-31" } }) };
  return (await act<{ id: number }>(page, "save_account", set)).id;
}
const type = async (page: Page, accountId: number, name: string, amount: number, date = "2026-11-13") =>
  (await act<{ id: number }>(page, "add_transaction", { accountId, direction: "out", name, amount, date })).id;
const balanceOf = async (page: Page, name: string) => (await ask(page, "accounts")).accounts.find((a: any) => a.name === name).balance;
const payments = async (page: Page) =>
  (await ask(page, "transactions", { filter: {}, offset: 0, limit: 1000 })).rows.map((r: any) => `${r.date} ${r.name} ${r.amount}`).sort();

/** Through the screens: opening 5,000, then 2.00 on 1, 1,000.00 on 17 and 5.00 on 30 November. */
async function importNovember(page: Page) {
  await go(page, { kind: "import" });
  await choose(page, "balance-check.csv");
  const read = file(page, "balance-check.csv");
  await expect(read).toContainText(/Balance checked|A question for you/);
  // With one account zanto doesn't ask.
  const asked = read.getByRole("combobox", { name: "Which account is this from?" });
  if (await asked.count()) {
    await asked.selectOption({ label: "Rent (USD)" });
    await button(read, "Continue").click();
  }
  await expect(read).toContainText("Rent");
  await bar(page).getByRole("button", { name: "Import", exact: true }).click();
}
const needsYou = (page: Page) => go(page, { kind: "import", tab: "todo", group: "pairs" });
const card = (page: Page, text: string, name = "") => page.getByRole("group", { name: `${text} ${name}`.trim() });
const undo = (page: Page) => button(toast(page), "Undo").click();

let rent: number;
test.beforeEach(async ({ page }) => {
  await start(page, { __mockEmpty: true });
  await act(page, "save_money_settings", { currency: "USD" });
  rent = await account(page, "Rent");
});

test("a rent the bank booked days later: one question, and Same payment counts it once", async ({ page }) => {
  await type(page, rent, "Landlord", 1000);
  expect(await balanceOf(page, "Rent")).toBe(4000);
  await importNovember(page);
  await expect(file(page, "balance-check.csv")).toContainText("3 added, 1 question for you");
  expect(await balanceOf(page, "Rent")).toBe(2993);
  await button(bar(page), "Decide 1 question").click();

  const open = card(page, TWIN, "Landlord");
  await expect(open).toContainText("You typed");
  await expect(open).toContainText("Statement");
  await expect(open).toContainText("balance-check.csv");
  await expect(open).not.toContainText("typed by you");
  // Only the day differs, on both lines.
  await expect(open.locator("mark")).toHaveText([/13 Nov.*differs/, /17 Nov.*differs/]);
  await expect(open.getByRole("button")).toHaveText(["Same payment", "Remove the typed one", "Both are right"]);
  await button(open, "Same payment").click();

  await expect(toast(page)).toContainText("Counted once");
  await expect(page.getByText("Nothing needs you.")).toBeVisible();
  expect(await balanceOf(page, "Rent")).toBe(3993);
  expect(await payments(page)).toEqual(["2026-11-01 FEE 2", "2026-11-17 Landlord 1000", "2026-11-30 FEE 5"]);

  await undo(page);
  await expect(open).toBeVisible();
  expect(await balanceOf(page, "Rent")).toBe(2993);
});

test("Same of one marked as not in the typed balance: the one that stays is still not in it", async ({ page }) => {
  await act(page, "save_account", { id: rent, name: "Rent", type: "checking", currency: "USD", balance: { amount: 2000, date: "2026-11-17" } });
  await type(page, rent, "Landlord", 1000, "2026-11-16");
  await go(page, { kind: "import" });
  await choose(page, "balance-check.csv");
  await expect(file(page, "balance-check.csv")).toContainText(/Balance checked|A question for you/);
  // The row of the 17th came after that balance.
  await page.evaluate(
    (id) => (window as any).app.ipc.importStatement("/files/balance-check.csv", id, { afterBalance: [1] }, null, null),
    rent,
  );
  expect(await balanceOf(page, "Rent")).toBe(995);
  await needsYou(page);
  await button(page.getByRole("group", { name: /^Is this the same payment twice/ }), "Same, count it once").click();
  await expect(page.getByText("Nothing needs you.")).toBeVisible();
  expect(await balanceOf(page, "Rent")).toBe(995);
  expect(await payments(page)).toContain("2026-11-17 Landlord 1000");
});

test("another amount: Same payment takes the statement's, Both are right is never asked again", async ({ page }) => {
  const id = await type(page, rent, "Landlord", 999.5);
  await importNovember(page);
  await needsYou(page);
  const open = card(page, TWIN, "Landlord");
  await expect(open.locator("mark")).toHaveCount(4);
  await button(open, "Same payment").click();
  await expect(page.getByText("Nothing needs you.")).toBeVisible();
  expect(await payments(page)).toContain("2026-11-17 Landlord 1000");

  await undo(page);
  await button(open, "Both are right").click();
  await expect(toast(page)).toContainText("Both are kept");
  await expect(open).toHaveCount(0);
  await act(page, "update_transaction", { id, set: { amount: 998 } });
  expect((await ask(page, "reviews")).matches).toEqual([]);
  await undo(page);
});

test("not in the statement: Remove the typed one, or Keep it, each with Undo", async ({ page }) => {
  await type(page, rent, "Cinema", 40);
  await importNovember(page);
  await needsYou(page);
  const open = card(page, MISSING, "Cinema");
  await expect(open).toContainText("You typed");
  await expect(open).not.toContainText("Statement");
  await expect(open.locator("mark")).toHaveCount(0);
  await expect(open.getByRole("button")).toHaveText(["Remove the typed one", "Keep it"]);

  await button(open, "Remove the typed one").click();
  await expect(toast(page)).toContainText("Removed the typed payment");
  await expect(page.getByText("Nothing needs you.")).toBeVisible();
  // The statement's closing balance.
  expect(await balanceOf(page, "Rent")).toBe(3993);
  await undo(page);
  await expect(open).toBeVisible();
  expect(await balanceOf(page, "Rent")).toBe(3953);

  await button(open, "Keep it").click();
  await expect(toast(page)).toContainText("Kept. zanto won't ask about it again.");
  await expect(open).toHaveCount(0);
  expect(await balanceOf(page, "Rent")).toBe(3953);
  await undo(page);
  await expect(open).toBeVisible();
});

test("several: the counts, the way there, and the focus goes to the next question", async ({ page }) => {
  await type(page, rent, "Landlord", 1000);
  await type(page, rent, "Cinema", 40);
  await importNovember(page);
  await expect(file(page, "balance-check.csv")).toContainText("2 questions for you");
  await expect(button(bar(page), "Decide 2 questions")).toBeVisible();
  await expect(button(page, /^Import, 2 waiting for you/)).toBeVisible();
  await go(page, { kind: "accounts" });
  await expect(title(page)).toHaveText("Accounts");
  await expect(page.getByRole("main")).toContainText("2 questions about your payments wait for you. Until then, everything counts.");
  await button(page.getByRole("main"), "Decide").click();
  await expect(group(page, "May belong together")).toHaveCount(0); // one group only: no tabs for it
  await expect(page.getByRole("main")).toContainText("Until you decide, everything counts.");

  // By keyboard alone.
  const cards = page.getByRole("group", { name: /^(Is this|You typed this)/ });
  await expect(cards).toHaveCount(2);
  const first = cards.first();
  await first.getByRole("button").first().focus();
  await page.keyboard.press("Enter");
  await expect(cards).toHaveCount(1);
  await expect(cards).toBeFocused();

  await go(page, { kind: "overview", month: "2026-11" });
  await button(page.getByRole("main"), "Show").click();
  await expect(page.getByRole("dialog", { name: "What needs you" })).toContainText("1 question about your payments waits for you. Until then, everything counts.");
});

test("a typed transfer: removing it takes both sides, and a deposit's line goes", async ({ page }) => {
  const savings = await account(page, "Savings", "savings", 100);
  const deposit = await account(page, "Fixed deposit", "investment", 100);
  const moved = await type(page, rent, "To savings", 300);
  await act(page, "link_transfer", { id: moved, accountId: savings });
  const put = await type(page, rent, "To deposit", 200);
  await act(page, "link_transfer", { id: put, accountId: deposit });
  await importNovember(page);
  await needsYou(page);

  const transfer = card(page, MISSING, "To savings");
  await expect(transfer).toContainText("A transfer to Savings. If you remove the typed one, its other side in Savings goes too.");
  const before = await payments(page);
  await button(transfer, "Remove the typed one").click();
  await expect(toast(page)).toContainText("Removed both sides of the transfer");
  await expect(transfer).toHaveCount(0);
  expect(await balanceOf(page, "Savings")).toBe(100);
  expect(await payments(page)).toHaveLength(before.length - 2);
  await undo(page);
  await expect(transfer).toBeVisible();
  expect(await balanceOf(page, "Savings")).toBe(400);
  expect(await payments(page)).toEqual(before);

  const paid = card(page, MISSING, "To deposit");
  await expect(paid).toContainText("A transfer to Fixed deposit. If you remove the typed one, its line on Fixed deposit goes too.");
  expect(await balanceOf(page, "Fixed deposit")).toBe(300);
  await button(paid, "Remove the typed one").click();
  await expect(toast(page)).toContainText("Removed both sides of the transfer");
  await expect(paid).toHaveCount(0);
  expect(await balanceOf(page, "Fixed deposit")).toBe(100);
});

for (const [name, direction, words, kind] of [
  ["paid-off-november.csv", "out", "A transfer to Savings. If you remove the typed one, the other side stays and counts as money in.", "income"],
  ["paid-off-september.csv", "in", "A transfer from Savings. If you remove the typed one, the other side stays and counts as money out.", "expense"],
]) {
  test(`a transfer whose other side a file has: it stays and counts as ${kind}`, async ({ page }) => {
    const savings = await account(page, "Savings", "savings", null);
    await go(page, { kind: "import" });
    await choose(page, name);
    const read = file(page, name);
    await read.getByRole("combobox", { name: "Which account is this from?" }).selectOption({ label: "Savings (USD)" });
    await button(read, "Continue").click();
    await bar(page).getByRole("button", { name: "Import", exact: true }).click();
    await expect(read).toContainText("added");
    const there = async () =>
      (await ask(page, "transactions", { filter: { accountIds: [savings] }, offset: 0, limit: 10 })).rows;
    const line = (await there()).find((r: any) => r.direction !== direction && r.date.endsWith("-01"));
    const { id } = await act<{ id: number }>(page, "add_transaction", { accountId: rent, direction, name: "Move", amount: line.amount, date: "2026-11-13" });
    await act(page, "link_transfer", { id, otherId: line.id });
    await importNovember(page);
    await needsYou(page);

    const open = card(page, MISSING, "Move");
    await expect(open).toContainText(words);
    await button(open, "Remove the typed one").click();
    await expect(toast(page)).toContainText("Removed the typed payment");
    await expect(open).toHaveCount(0);
    expect((await there()).find((r: any) => r.id === line.id).kind).toBe(kind);
    expect((await payments(page)).filter((p: string) => p.includes(" Move "))).toEqual([]);
  });
}

test("both sides asked about: one removal answers both, and both at once works", async ({ page }) => {
  const savings = await account(page, "Savings", "savings", 100);
  await importNovember(page);
  await go(page, { kind: "import" });
  await choose(page, "paid-off-november.csv");
  const read = file(page, "paid-off-november.csv");
  await read.getByRole("combobox", { name: "Which account is this from?" }).selectOption({ label: "Savings (USD)" });
  await button(read, "Continue").click();
  await bar(page).getByRole("button", { name: "Import", exact: true }).click();
  await expect(read).toContainText("added");
  const id = await type(page, rent, "To savings", 300);
  await act(page, "link_transfer", { id, accountId: savings });
  const open = (await ask(page, "reviews")).matches;
  expect(open.map((m: any) => m.otherTyped)).toEqual([true, true]);
  const before = await payments(page);
  const { change } = await act<{ change: number }>(page, "remove_typed", { ids: open.map((m: any) => m.id) });
  expect((await ask(page, "reviews")).matches).toEqual([]);
  expect(await payments(page)).toHaveLength(before.length - 2);
  await act(page, "undo", { ids: [change] });
  expect(await payments(page)).toEqual(before);

  await needsYou(page);
  const cards = page.getByRole("group", { name: /^You typed this/ });
  await expect(cards).toHaveCount(2);
  await button(cards.first(), "Remove the typed one").click();
  await expect(toast(page)).toContainText("Removed both sides of the transfer");
  await expect(page.getByText("Nothing needs you.")).toBeVisible();
  expect(await payments(page)).toHaveLength(before.length - 2);
});

test("a payment changed or deleted elsewhere while its question is shown", async ({ page }) => {
  const id = await type(page, rent, "Cinema", 40);
  await importNovember(page);
  await needsYou(page);
  await expect(card(page, MISSING, "Cinema")).toBeVisible();
  // Now it may be the 1,000.00 of the statement: another question takes its place.
  await act(page, "update_transaction", { id, set: { amount: 1000 } });
  await expect(card(page, TWIN, "Cinema")).toBeVisible();
  await expect(card(page, MISSING, "Cinema")).toHaveCount(0);
  await act(page, "delete_transactions", { ids: [id] });
  await expect(page.getByText("Nothing needs you.")).toBeVisible();
});

test("typed after the import, inside its days: asked at once; without the statement, not at all", async ({ page }) => {
  await importNovember(page);
  await expect(file(page, "balance-check.csv")).not.toContainText("for you");
  await type(page, rent, "Cinema", 40);
  await needsYou(page);
  await expect(card(page, MISSING, "Cinema")).toBeVisible();
  const [statement] = (await ask(page, "statements")).statements;
  await act(page, "remove_statement", { id: statement.id });
  await expect(page.getByText("Nothing needs you.")).toBeVisible();
});

test("the statement's payment deleted and then typed: not said to be missing", async ({ page }) => {
  await importNovember(page);
  await act(page, "delete_transactions", { ids: [await trf(page)] });
  await type(page, rent, "Landlord", 1000);
  expect((await ask(page, "reviews")).matches).toEqual([]);
});

test("Same payment onto the day of the typed balance: the payment is in that balance", async ({ page }) => {
  await act(page, "save_account", { id: rent, name: "Rent", type: "checking", currency: "USD", balance: { amount: 3000, date: "2026-11-17" } });
  await type(page, rent, "Landlord", 1000);
  expect(await balanceOf(page, "Rent")).toBe(3000);
  await importNovember(page);
  const before = await balanceOf(page, "Rent");
  await needsYou(page);
  await button(card(page, TWIN, "Landlord"), "Same payment").click();
  await expect(page.getByText("Nothing needs you.")).toBeVisible();
  expect(await balanceOf(page, "Rent")).toBe(before);
});

const trf = async (page: Page) => (await ask(page, "transactions", { filter: { text: "TRF" }, offset: 0, limit: 10 })).rows[0].id;

test("Same payment keeps the correction of the statement's payment", async ({ page }) => {
  await importNovember(page);
  await act(page, "update_transaction", { id: await trf(page), set: { date: "2026-11-16", amount: 1030 } });
  await type(page, rent, "Landlord", 1000, "2026-11-10");
  await needsYou(page);
  await button(card(page, TWIN, "Landlord"), "Same payment").click();
  await expect(page.getByText("Nothing needs you.")).toBeVisible();
  expect(await payments(page)).toContain("2026-11-16 Landlord 1030");
  expect(await balanceOf(page, "Rent")).toBe(3963);
});

test("Same payment of two transfers leaves one transfer, or is refused", async ({ page }) => {
  const savings = await account(page, "Savings", "savings", 100);
  const cash = await account(page, "Cash", "cash", 100);
  const moved = await type(page, rent, "To savings", 1000, "2026-11-10");
  await act(page, "link_transfer", { id: moved, accountId: savings });
  await importNovember(page);
  await act(page, "link_transfer", { id: await trf(page), accountId: cash });
  await needsYou(page);
  const open = card(page, TWIN, "To savings");
  await button(open, "Same payment").click();
  await expect(toast(page)).toContainText(
    'One of these payments is a transfer with Savings, the other with Cash. Open one of them in Transactions and choose "Not a transfer", then answer again.',
  );
  await expect(open).toBeVisible();
  // Answered with another one, it says which payment it is.
  await type(page, rent, "Sofa", 40);
  const ids = (await ask(page, "reviews")).matches.sort((a: any, b: any) => Number(a.reason === "missing") - Number(b.reason === "missing")).map((m: any) => m.id);
  await expect(act(page, "confirm_matches", { ids })).rejects.toThrow("To savings, 10 Nov, 1000.00: One of these payments");
  expect((await ask(page, "reviews")).matches).toHaveLength(2);
  await act(page, "remove_typed", { ids: [ids[1]] });

  await act(page, "unlink_transfer", { id: await trf(page) });
  // The line on Cash counts again, so it goes.
  const extra = (await ask(page, "transactions", { filter: { accountIds: [cash] }, offset: 0, limit: 10 })).rows;
  await act(page, "delete_transactions", { ids: extra.map((r: any) => r.id) });
  await act(page, "link_transfer", { id: await trf(page), accountId: savings });
  await button(open, "Same payment").click();
  await expect(page.getByText("Nothing needs you.")).toBeVisible();
  const rows = (await ask(page, "transactions", { filter: {}, offset: 0, limit: 100 })).rows.filter((r: any) => r.name !== "FEE");
  expect(rows.map((r: any) => `${r.account} ${r.kind} ${r.date}`).sort()).toEqual(["Rent transfer 2026-11-17", "Savings transfer 2026-11-17"]);
});

test("two balances of 0 say nothing about the month between them", async ({ page }) => {
  const card_ = await account(page, "Visa", "checking", null);
  for (const name of ["paid-off-september.csv", "paid-off-november.csv"]) {
    const { statement } = { statement: name };
    await go(page, { kind: "import" });
    await choose(page, statement);
    const read = file(page, name);
    await read.getByRole("combobox", { name: "Which account is this from?" }).selectOption({ label: "Visa (USD)" });
    await button(read, "Continue").click();
    await expect(read).toContainText("Visa");
    await bar(page).getByRole("button", { name: "Import", exact: true }).click();
    await expect(read).toContainText("added");
  }
  expect((await ask(page, "statements")).statements.map((s: any) => s.status)).toEqual(["verified", "verified"]);
  await type(page, card_, "Cinema", 40, "2026-10-15");
  expect((await ask(page, "reviews")).matches).toEqual([]);
});

test("pictures of both cards: light, dark and narrow", async ({ page }, info) => {
  test.skip(info.project.name !== "webkit", "the Mac app runs in WebKit");
  const savings = await account(page, "Savings", "savings", 100);
  await type(page, rent, "Landlord", 999.5);
  const moved = await type(page, rent, "To savings", 300);
  await act(page, "link_transfer", { id: moved, accountId: savings });
  await importNovember(page);
  await tab(page, "Needs you").click();
  for (const [name, scheme, width] of [["light", "light", 1100], ["dark", "dark", 1100], ["narrow", "light", 560]] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await page.setViewportSize({ width, height: 760 });
    await expect(card(page, TWIN, "Landlord")).toBeVisible();
    await page.screenshot({ path: `../../.zanto/pairs-shots/${name}.png` });
  }
});
