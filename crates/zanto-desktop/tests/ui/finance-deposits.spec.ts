import { test, expect, type Page } from "@playwright/test";
import { closed } from "./app";
import { answer, bar, button, choose, file, go, row, start, title, toast } from "./finance";

// Accounts that only have a balance: "Deposit or investment". The mock's day is 20 December 2026.

const NAME = "Pune deposit";
const main = (page: Page) => page.getByRole("main");
const dialog = (page: Page) => page.getByRole("dialog").last();
const card = (page: Page, name = NAME) => main(page).getByRole("listitem").filter({ has: page.getByRole("heading", { name, exact: true }) });
const together = (page: Page) => page.getByRole("region", { name: "All accounts together" });
const action = (page: Page, name: string, args: object) => page.evaluate(([n, a]) => (window as any).app.ipc.financeAction(n, a), [name, args] as const);
const ask = (page: Page, name: string, args: object = {}) => page.evaluate(([n, a]) => (window as any).app.ipc.financeQuery(n, a), [name, args] as const);

/** As the Rust side would hold it: added, with a typed balance if one is given. */
async function deposit(page: Page, amount?: number, date = "2026-12-20", name = NAME, currency = "INR"): Promise<number> {
  const balance = amount === undefined ? undefined : { amount, date };
  return (await action(page, "save_account", { name, type: "investment", currency, ...(balance && { balance }) })).id;
}

async function addByHand(page: Page, worth: string, currency = "INR") {
  await button(main(page), "Add an account").click();
  await dialog(page).getByRole("textbox", { name: "Name" }).fill(NAME);
  await dialog(page).getByRole("combobox", { name: "Kind" }).selectOption("Deposit or investment");
  await dialog(page).getByRole("combobox", { name: "Currency" }).selectOption(currency);
  await dialog(page).getByRole("textbox", { name: "What it is worth" }).fill(worth);
  await expect(dialog(page).getByLabel("On", { exact: true })).toHaveValue("2026-12-20");
  await button(dialog(page), "Add").click();
  await closed(page.getByRole("dialog"));
}

const menu = async (page: Page, item: string, name = NAME) => {
  await button(main(page), `More for ${name}`).click();
  await page.getByRole("menuitem", { name: item }).click();
};

test.beforeEach(async ({ page }) => {
  await start(page);
  await go(page, { kind: "accounts" });
});

test("it is added with its balance, and its card speaks of no statements or payments", async ({ page }) => {
  await addByHand(page, "200,000");
  await expect(card(page)).toContainText("Deposit or investment · as of 20 Dec 2026");
  await expect(button(card(page), /^Pune deposit: 200,000\.00 INR as of 20 Dec 2026, change the balance$/)).toBeVisible();
  await expect(card(page)).not.toContainText(/payment|statement|Only|No balance/i);
  await expect(card(page).getByRole("button")).toHaveCount(2);
  await button(main(page), `More for ${NAME}`).click();
  await expect(page.getByRole("menuitem")).toHaveText(["Change balance…", "Show transfers", "Change…"]);
});

test("without a balance it says so, and the totals say that they aren't exact", async ({ page }) => {
  await addByHand(page, "");
  await expect(card(page)).toContainText("No balance yet.");
  await expect(card(page)).not.toContainText("0.00");
  await expect(together(page)).toContainText(`Not exact: the balance of ${NAME} is unknown`);
  await button(card(page), `Type the balance of ${NAME}`).click();
  await expect(dialog(page)).toContainText("No balance yet.");
  await go(page, { kind: "overview" });
  const entry = main(page).getByRole("button", { name: new RegExp(`^${NAME}`) });
  await expect(entry).toHaveText(/No balance yet\s*$/);
});

test("Change balance takes an amount and a day that has come", async ({ page }) => {
  await deposit(page, 200_000, "2026-12-03");
  await menu(page, "Change balance…");
  const sheet = dialog(page);
  await expect(sheet).toContainText("Last: 200,000.00 INR on 3 Dec 2026");
  await expect(sheet).not.toContainText("zanto expected");
  const amount = sheet.getByRole("textbox", { name: "What it is worth (INR)" });
  await expect(amount).toBeFocused();
  await expect(button(sheet, "Save")).toBeDisabled();
  await amount.fill("283,000");
  await sheet.getByLabel("On", { exact: true }).fill("2026-12-21");
  await expect(sheet.getByRole("alert")).toHaveText("This day is still to come.");
  await expect(button(sheet, "Save")).toBeDisabled();
  await sheet.getByLabel("On", { exact: true }).fill("2026-12-20");
  // By keyboard alone.
  await amount.press("Enter");
  await closed(page.getByRole("dialog"));
  await expect(card(page)).toContainText("283,000.00 INR");
  await expect(card(page)).toContainText("as of 20 Dec 2026");
  await expect(toast(page)).toContainText(`Saved the balance of ${NAME}`);
  await button(toast(page), "Undo").click();
  await expect(card(page)).toContainText("200,000.00 INR");
});

test("the kind can't change, and the currency only until a balance is typed", async ({ page }) => {
  await deposit(page);
  await menu(page, "Change…");
  const sheet = dialog(page);
  await expect(sheet.getByRole("combobox", { name: "Kind" })).toBeDisabled();
  await expect(sheet).toContainText("This kind can't be changed.");
  await expect(sheet.getByRole("combobox", { name: "Currency" })).toBeEnabled();
  await expect(sheet.getByRole("textbox")).toHaveCount(1);
  await button(sheet, "Close").click();
  await closed(page.getByRole("dialog"));

  await button(card(page), `Type the balance of ${NAME}`).click();
  await dialog(page).getByRole("textbox", { name: /What it is worth/ }).fill("5000");
  await button(dialog(page), "Save").click();
  await closed(page.getByRole("dialog"));
  await menu(page, "Change…");
  await expect(dialog(page).getByRole("combobox", { name: "Currency" })).toBeDisabled();
  await expect(dialog(page)).toContainText("This can't change, because a balance is typed in it.");
  await button(dialog(page), "Close").click();
  await closed(page.getByRole("dialog"));

  // No other account can be made one.
  await menu(page, "Change…", "Everyday");
  await expect(dialog(page).getByRole("combobox", { name: "Kind" }).locator("option")).toHaveText(["Bank account", "Savings", "Credit card", "Cash"]);
});

test("closing says that the balance becomes 0 today; reopening and Undo", async ({ page }) => {
  await deposit(page, 200_000, "2026-12-03");
  const inr = () => together(page).getByText("Together in INR").locator("..");
  await expect(inr()).toContainText("200,000.00 INR");
  await menu(page, "Change…");
  await expect(dialog(page)).toContainText("Closing it sets its balance to 0 today.");
  await expect(button(dialog(page), "Delete")).toBeVisible();
  await button(dialog(page), "Close account").click();
  await closed(page.getByRole("dialog"));
  await expect(toast(page)).toContainText(`Closed ${NAME}. Its balance is 0 as of today.`);
  await expect(inr()).toContainText("0.00 INR");
  await expect(page.getByRole("region", { name: "Closed accounts" })).toContainText("0.00 INR");
  await button(toast(page), "Undo").click();
  await expect(page.getByRole("region", { name: "Closed accounts" })).toHaveCount(0);
  await expect(inr()).toContainText("200,000.00 INR");

  await menu(page, "Change…");
  await button(dialog(page), "Close account").click();
  await closed(page.getByRole("dialog"));
  await button(main(page), `Reopen ${NAME}`).click();
  await expect(toast(page)).toContainText(`${NAME} is open again. Type its balance if it isn't 0.`);
  await expect(card(page)).toContainText("0.00 INR");
});

test("Overview lists it with its day, names an old balance, and leaves its currency out of the switch", async ({ page }) => {
  await deposit(page, 200_000, "2026-11-01");
  await action(page, "save_rate", { from: "INR", rate: 0.012 });
  const old = `Includes ${NAME}, last typed on 1 Nov 2026.`;
  await expect(together(page).getByText(old)).toHaveCount(2); // its currency, and everything
  await go(page, { kind: "overview" });
  const accounts = main(page).getByRole("heading", { name: "Accounts" }).locator("..").locator("..");
  await expect(accounts.getByRole("button", { name: new RegExp(`^${NAME}`) })).toHaveText(/As of 1 Nov 2026\s*200,000\.00 INR$/);
  await expect(accounts.getByText(old)).toHaveCount(2);
  await expect(main(page).getByRole("combobox", { name: "Currency" }).locator("option")).toHaveText(["USD", "EUR"]);

  await button(main(page), "Hide amounts").click();
  await expect(accounts).not.toContainText("200,000");
  await expect(accounts.getByRole("button", { name: new RegExp(`^${NAME}`) })).toHaveText(/•••$/);
});

test("one currency to switch between still writes the currency beside every amount", async ({ page }) => {
  await start(page, { __mockEmpty: true });
  await action(page, "save_account", { name: "Everyday", type: "checking", currency: "USD" });
  await deposit(page, 200_000);
  await go(page, { kind: "overview" });
  await expect(main(page).getByRole("combobox", { name: "Currency" })).toHaveCount(0);
  await expect(main(page)).toContainText("Together in USD");
  await expect(main(page)).toContainText("Together in INR");
  await expect(main(page)).toContainText("200,000.00 INR");
  await expect(page.getByRole("region", { name: /^Numbers of/ })).toContainText("USD");

  await action(page, "save_budget", { category: "Groceries", currency: "USD", limit: 100 });
  await go(page, { kind: "budgets" });
  await expect(main(page)).toContainText("100.00 USD left");
});

test("a deposit alone is not an empty Overview", async ({ page }) => {
  await start(page, { __mockEmpty: true });
  await deposit(page, 200_000);
  await go(page, { kind: "overview" });
  await expect(main(page)).toContainText("200,000.00");
  await expect(main(page)).not.toContainText("Here you see what came in");
});

/** A payment out of or into Everyday, opened at "Where did it go?". */
async function transfer(page: Page, direction: "in" | "out") {
  await action(page, "add_transaction", { accountId: 1, direction, name: "NEFT TD 4471", amount: 1000, date: "2026-12-19" });
  await go(page, { kind: "transactions", filter: { text: "NEFT TD" } });
  await button(row(page, "NEFT TD"), "NEFT TD 4471").click();
  await button(dialog(page), "This is a transfer…").click();
  await dialog(page).getByRole("radio", { name: /Another account of mine/ }).check();
}

test("a transfer to it in another currency asks what arrived, and needs no typing after", async ({ page }) => {
  await deposit(page, 200_000, "2026-12-18");
  await transfer(page, "out");
  const sheet = dialog(page);
  await sheet.getByRole("combobox", { name: "Which account?" }).selectOption(`${NAME} (INR)`);
  await expect(sheet).toContainText("zanto adds the other side there");
  await expect(sheet).not.toContainText("You type its balance yourself");
  await expect(button(sheet, "Save as transfer")).toBeDisabled();
  await sheet.getByRole("textbox", { name: "How much arrived (INR)?" }).fill("83000");
  await button(sheet, "Save as transfer").click();
  await closed(page.getByRole("dialog"));
  await expect(toast(page)).toContainText(`Saved as a transfer. ${NAME} is now 283,000.00 INR.`);
  expect((await ask(page, "accounts")).accounts.at(-1)).toMatchObject({ name: NAME, balance: 283_000 });
  await button(toast(page), "Undo").click();
  await expect.poll(async () => (await ask(page, "accounts")).accounts.at(-1).balance).toBe(200_000);
});

// ── Transfers move the balance ──

/** The owner's case: 5,000 typed for 1 November, Everyday 9,117.09, and 400 paid into the
 * deposit on 26 November. `marked`: already marked as moved there. */
async function owner(page: Page, { marked = false, typed = "2026-11-01" as string | null, date = "2026-11-26", amount = 400, direction = "out" } = {}) {
  await start(page, { __mockEmpty: true });
  const everyday = (await action(page, "save_account", { name: "Everyday", type: "checking", currency: "USD" })).id;
  const pune = await deposit(page, typed ? 5000 : undefined, typed ?? undefined, NAME, "USD");
  const { id } = await action(page, "add_transaction", { accountId: everyday, direction, name: "NEFT TD 4471", amount, date });
  await action(page, "save_account", { id: everyday, name: "Everyday", type: "checking", currency: "USD", balance: { amount: 9117.09, date: "2026-12-20" } });
  if (marked) await action(page, "link_transfer", { id, accountId: pune });
  return { everyday, pune, id: id as number };
}
const balanceOf = async (page: Page, id: number) => (await ask(page, "accounts")).accounts.find((a: any) => a.id === id).balance;
/** A statement of Everyday, imported. */
async function read(page: Page, name: string) {
  await go(page, { kind: "import" });
  await choose(page, name);
  await file(page, name).getByRole("combobox", { name: "Which account is this from?" }).selectOption({ label: "Everyday (USD)" });
  await button(file(page, name), "Continue").click();
  await bar(page).getByRole("button", { name: "Import", exact: true }).click();
}
const rowsOf = async (page: Page, id: number) => (await ask(page, "transactions", { filter: { accountIds: [id] }, offset: 0, limit: 100 })).total;
const earned = async (page: Page) => (await ask(page, "transactions", { filter: { counts: "income" }, offset: 0, limit: 100 })).total;

/** Opens the payment on Everyday, or its line on the deposit, in the list. */
async function open(page: Page, account = "Everyday") {
  await go(page, { kind: "transactions", filter: { text: "NEFT TD" } });
  await button(row(page, "NEFT TD").filter({ has: page.getByRole("cell", { name: account, exact: true }) }), "NEFT TD 4471").click();
}

/** Marks it, by the sheet. */
async function mark(page: Page) {
  await open(page);
  await button(dialog(page), "This is a transfer…").click();
  await dialog(page).getByRole("radio", { name: /Another account of mine/ }).check();
  await dialog(page).getByRole("combobox", { name: "Which account?" }).selectOption({ label: NAME });
  await expect(dialog(page).getByRole("textbox")).toHaveCount(0);
  await button(dialog(page), "Save as transfer").click();
}
const line = (page: Page) => card(page).getByRole("button", { name: /^Your balance on/ });

test("the owner's case: 400 marked as moved there makes 5,400 by itself", async ({ page }) => {
  const { pune } = await owner(page);
  const spent = async () => (await ask(page, "overview", { month: "2026-11" })).spent;
  expect(await spent()).toBe(400);
  await mark(page);
  await expect(toast(page)).toContainText(`Saved as a transfer. ${NAME} is now 5,400.00 USD.`);
  // No second window.
  await closed(page.getByRole("dialog"));
  expect(await spent()).toBe(0);

  await go(page, { kind: "accounts" });
  await expect(button(card(page), `${NAME}: 5,400.00 as of 26 Nov 2026, change the balance`)).toBeVisible();
  await expect(card(page)).toContainText("Deposit or investment · as of 26 Nov 2026");
  await expect(line(page)).toHaveText("Your balance on 1 Nov 2026, and 1 transfer after it");
  await expect(together(page)).toContainText("14,517.09");
  await expect(together(page)).toContainText(`Includes ${NAME}, last typed on 1 Nov 2026.`);

  // The number still changes the balance, and the sheet says what zanto has.
  await button(card(page), /change the balance$/).click();
  await expect(dialog(page)).toContainText("zanto has 5,400.00 USD: your balance of 1 Nov 2026 and 1 transfer after it.");
  await expect(dialog(page)).toContainText("Includes every transfer up to this day.");
  await expect(dialog(page)).not.toContainText("Last:");
  await button(dialog(page), "Close").click();
  await closed(page.getByRole("dialog"));

  // The line opens its transfers, by keyboard too.
  await line(page).press("Enter");
  await expect(title(page)).toHaveText("Transactions");
  await expect(main(page).getByRole("list", { name: "Active filters" })).toContainText(NAME);
  await expect(row(page, "NEFT TD")).toHaveCount(1);
  await expect(row(page, "NEFT TD")).toContainText("From Everyday");
  await expect(row(page, "NEFT TD").getByRole("combobox")).toHaveCount(0);

  await go(page, { kind: "accounts" });
  await menu(page, "Show transfers");
  await expect(row(page, "NEFT TD")).toHaveCount(1);
  await go(page, { kind: "overview" });
  await expect(main(page).getByRole("button", { name: new RegExp(`^${NAME}`) })).toHaveText(/As of 26 Nov 2026\s*5,400\.00$/);
  expect(await balanceOf(page, pune)).toBe(5400);
});

test("Undo after marking takes the balance and the line back", async ({ page }) => {
  const { pune } = await owner(page);
  await mark(page);
  await button(toast(page), "Undo").click();
  await expect.poll(() => balanceOf(page, pune)).toBe(5000);
  expect(await rowsOf(page, pune)).toBe(0);
  await go(page, { kind: "accounts" });
  await expect(line(page)).toHaveCount(0);
  await button(card(page), /change the balance$/).click();
  await expect(dialog(page)).toContainText("Last: 5,000.00 USD on 1 Nov 2026");
});

// The example of spec 13, with exactly its numbers.
test("in another currency the example of the spec gives its numbers", async ({ page }) => {
  await start(page, { __mockEmpty: true });
  const everyday = (await action(page, "save_account", { name: "Everyday", type: "checking", currency: "USD", balance: { amount: 5000, date: "2026-12-18" } })).id;
  await deposit(page, 200_000, "2026-12-18");
  await action(page, "save_rate", { from: "INR", rate: 0.012 });
  await go(page, { kind: "accounts" });
  const all = together(page).getByText("Everything, at your rates").locator("..");
  await expect(all).toContainText("7,400.00 USD");
  await action(page, "add_transaction", { accountId: everyday, direction: "out", name: "NEFT TD 4471", amount: 1000, date: "2026-12-19" });
  await expect(all).toContainText("6,400.00 USD");
  await open(page);
  await button(dialog(page), "This is a transfer…").click();
  await dialog(page).getByRole("radio", { name: /Another account of mine/ }).check();
  await dialog(page).getByRole("combobox", { name: "Which account?" }).selectOption(`${NAME} (INR)`);
  await dialog(page).getByRole("textbox", { name: "How much arrived (INR)?" }).fill("83000");
  await button(dialog(page), "Save as transfer").click();
  await closed(page.getByRole("dialog"));
  await go(page, { kind: "accounts" });
  await expect(card(page)).toContainText("283,000.00 INR");
  await expect(card(page, "Everyday")).toContainText("4,000.00 USD");
  await expect(all).toContainText("7,396.00 USD");
  expect((await ask(page, "overview")).spent).toBe(0);
  await button(card(page), /change the balance$/).click();
  await dialog(page).getByRole("textbox", { name: /What it is worth/ }).fill("284500");
  await button(dialog(page), "Save").click();
  await closed(page.getByRole("dialog"));
  await expect(all).toContainText("7,414.00 USD");
  // Typing covers what was before: no transfer is left after it.
  await expect(line(page)).toHaveCount(0);
  expect((await ask(page, "overview")).spent).toBe(0);
});

for (const side of ["Everyday", NAME]) {
  test(`"Not a transfer" from ${side} removes the line, and Undo brings it back`, async ({ page }) => {
    const { pune } = await owner(page, { marked: true });
    await open(page, side);
    await button(dialog(page), "Not a transfer").click();
    await expect(toast(page)).toContainText(`No longer a transfer. The line on ${NAME} is removed.`);
    // The sheet of the removed line has nothing left to show.
    if (side === NAME) await closed(page.getByRole("dialog"));
    else {
      await expect(button(dialog(page), "This is a transfer…")).toBeVisible();
      await button(dialog(page), "Close").click();
      await closed(page.getByRole("dialog"));
    }
    expect([await balanceOf(page, pune), await rowsOf(page, pune), await earned(page)]).toEqual([5000, 0, 0]);
    await button(toast(page), "Undo").click();
    await expect.poll(() => balanceOf(page, pune)).toBe(5400);
    expect(await rowsOf(page, pune)).toBe(1);
  });

  test(`"Delete both sides" from ${side} leaves nothing, and Undo brings both back`, async ({ page }) => {
    const { pune } = await owner(page, { marked: true });
    await open(page, side);
    await expect(dialog(page).getByRole("textbox", { name: /^Amount/ })).toBeDisabled();
    await expect(dialog(page).getByRole("combobox", { name: "Account" })).toBeDisabled();
    await button(dialog(page), "Delete both sides").click();
    await expect(toast(page)).toContainText("Deleted both sides");
    expect([await balanceOf(page, pune), await rowsOf(page, pune), await earned(page)]).toEqual([5000, 0, 0]);
    await button(toast(page), "Undo").click();
    await expect.poll(() => balanceOf(page, pune)).toBe(5400);
  });
}

test("selected in the list, the line is no payment to sort, and deleting it names both", async ({ page }) => {
  const { pune } = await owner(page, { marked: true });
  await go(page, { kind: "transactions", filter: { accountIds: [pune] } });
  await row(page, "NEFT TD").getByRole("checkbox").check();
  await button(main(page), "Delete").click();
  await expect(dialog(page)).toContainText("Delete 2 payments?");
  await expect(dialog(page)).toContainText("One of them is the other side of a transfer.");
  await button(dialog(page), "Delete 2 payments").click();
  await expect.poll(() => balanceOf(page, pune)).toBe(5000);
  expect(await rowsOf(page, pune)).toBe(0);
});

test("removing the statement of the payment removes the line, and Undo brings it back", async ({ page }) => {
  const pune = await deposit(page, 5000, "2026-11-01", NAME, "USD");
  await read(page, "june.pdf");
  await expect.poll(async () => (await ask(page, "transactions", { filter: { text: "HARBOR DENTAL", from: "2026-12-19" }, offset: 0, limit: 9 })).total).toBe(1);
  const [paid] = (await ask(page, "transactions", { filter: { text: "HARBOR DENTAL", from: "2026-12-19" }, offset: 0, limit: 9 })).rows;
  await action(page, "link_transfer", { id: paid.id, accountId: pune });
  expect(await balanceOf(page, pune)).toBe(5060);
  const income = await earned(page);
  const { change } = await action(page, "remove_statement", { id: paid.statement.id });
  expect([await balanceOf(page, pune), await rowsOf(page, pune), await earned(page)]).toEqual([5000, 0, income]);
  await action(page, "undo", { ids: [change] });
  expect(await balanceOf(page, pune)).toBe(5060);
});

test("money back lowers it, and below 0 it says what to do", async ({ page }) => {
  const { everyday, pune } = await owner(page, { marked: true });
  const back = async (amount: number) => {
    const name = `BACK ${amount}`;
    await action(page, "add_transaction", { accountId: everyday, direction: "in", name, amount, date: "2026-12-01" });
    await go(page, { kind: "transactions", filter: { text: name } });
    await button(row(page, name), name).click();
    await button(dialog(page), "This is a transfer…").click();
    await dialog(page).getByRole("radio", { name: /Another account of mine/ }).check();
    await dialog(page).getByRole("combobox", { name: "Which account?" }).selectOption({ label: NAME });
    await button(dialog(page), "Save as transfer").click();
    await closed(page.getByRole("dialog"));
  };
  await back(100);
  await expect(toast(page)).toContainText(`Saved as a transfer. ${NAME} is now 5,300.00 USD.`);
  await back(6000);
  await expect(toast(page)).toContainText(`Saved as a transfer. ${NAME} is now −700.00 USD. Type what is left in it, or close it.`);
  await go(page, { kind: "accounts" });
  await expect(card(page)).toContainText("−700.00");
  await expect(line(page)).toHaveText("Your balance on 1 Nov 2026, and 3 transfers after it");
  expect(await balanceOf(page, pune)).toBe(-700);
});

for (const date of ["2026-10-31", "2026-11-01"]) {
  test(`a transfer of ${date} is in the balance of 1 November already, and it says so`, async ({ page }) => {
    const { pune } = await owner(page, { date });
    await mark(page);
    await expect(toast(page)).toContainText(`Saved as a transfer. Your balance of 1 Nov 2026 already has it, so ${NAME} stays 5,000.00 USD. If not, change the balance.`);
    expect(await balanceOf(page, pune)).toBe(5000);
    await go(page, { kind: "accounts" });
    await expect(line(page)).toHaveCount(0);
    await expect(card(page)).toContainText("as of 1 Nov 2026");
    await button(toast(page), "Undo").click();
    await expect.poll(() => rowsOf(page, pune)).toBe(0);
  });
}

test("a balance typed after marking covers its day, and an earlier one does not", async ({ page }) => {
  const { pune } = await owner(page, { marked: true, typed: null });
  const type = (amount: number, date: string) => action(page, "save_account", { id: pune, name: NAME, type: "investment", currency: "USD", balance: { amount, date } });
  await type(5000, "2026-11-25");
  expect(await balanceOf(page, pune)).toBe(5400);
  await type(5000, "2026-11-26");
  expect(await balanceOf(page, pune)).toBe(5000);
});

test("without a balance it counts the transfers, and adds them up to none", async ({ page }) => {
  const { pune } = await owner(page, { typed: null });
  await mark(page);
  await expect(toast(page)).toContainText(`Saved as a transfer. Type the balance of ${NAME} once, and zanto counts from there.`);
  await go(page, { kind: "accounts" });
  await expect(card(page)).toContainText("No balance yet. It has 1 transfer.");
  await expect(card(page)).not.toContainText("400");
  await expect(together(page)).toContainText(`Not exact: the balance of ${NAME} is unknown`);
  await button(card(page), `Type the balance of ${NAME}`).click();
  await expect(dialog(page)).toContainText("No balance yet. It has 1 transfer.");
  await button(dialog(page), "Close").click();
  await closed(page.getByRole("dialog"));
  await menu(page, "Show transfers");
  await expect(row(page, "NEFT TD")).toContainText("From Everyday");
  expect(await rowsOf(page, pune)).toBe(1);
});

test("a transfer dated after today is not in the balance yet, and it says from when", async ({ page }) => {
  const { pune } = await owner(page, { date: "2026-12-28" });
  await mark(page);
  await expect(toast(page)).toContainText(`Saved as a transfer. It is dated 28 Dec 2026, so ${NAME} is still 5,000.00 USD. zanto counts it from that day.`);
  expect(await balanceOf(page, pune)).toBe(5000);
  expect((await ask(page, "accounts", { on: "2026-12-28" })).accounts.find((a: any) => a.id === pune).balance).toBe(5400);
});

test("a transfer marked before gets its account by \"Choose the account…\"", async ({ page }) => {
  const { pune, id } = await owner(page);
  await action(page, "link_transfer", { id, outside: true });
  expect(await balanceOf(page, pune)).toBe(5000);
  await open(page);
  await button(dialog(page), "Choose the account…").press("Enter");
  await expect(dialog(page)).toContainText("Where did it go?");
  await expect(dialog(page).getByRole("radio", { name: /isn't in zanto/ })).toHaveCount(0);
  await dialog(page).getByRole("radio", { name: /Another account of mine/ }).check();
  await dialog(page).getByRole("combobox", { name: "Which account?" }).selectOption({ label: NAME });
  await button(dialog(page), "Save as transfer").click();
  await expect(toast(page)).toContainText(`${NAME} is now 5,400.00 USD.`);
  expect(await balanceOf(page, pune)).toBe(5400);
  // With a side there, it isn't offered.
  await open(page);
  await expect(button(dialog(page), "Not a transfer")).toBeVisible();
  await expect(button(dialog(page), "Choose the account…")).toHaveCount(0);
});

for (const marked of ["the typed one", "both"]) {
  test(`"same payment" after marking ${marked} leaves one line on the deposit`, async ({ page }) => {
    await start(page, { __mockEmpty: true });
    const everyday = (await action(page, "save_account", { name: "Everyday", type: "checking", currency: "USD" })).id;
    // With two, the file asks which.
    await action(page, "save_account", { name: "Rainy day", type: "savings", currency: "USD" });
    const pune = await deposit(page, 5000, "2026-11-01", NAME, "USD");
    const typed = await action(page, "add_transaction", { accountId: everyday, direction: "out", name: "To the deposit", amount: 17.3, date: "2026-12-17" });
    await action(page, "link_transfer", { id: typed.id, accountId: pune });
    await read(page, "overlap.pdf");
    const waiting = async () => (await ask(page, "reviews")).matches.filter((m: any) => m.first.id === typed.id);
    await expect.poll(async () => (await waiting()).length).toBe(1);
    const [match] = await waiting();
    if (marked === "both") await action(page, "link_transfer", { id: match.second.id, accountId: pune });
    await action(page, "confirm_matches", { ids: [match.id] });
    expect([await balanceOf(page, pune), await rowsOf(page, pune)]).toEqual([5017.3, 1]);
  });
}

test("closing covers the transfers, and reopening keeps the 0", async ({ page }) => {
  const { pune } = await owner(page, { marked: true });
  await go(page, { kind: "accounts" });
  await menu(page, "Change…");
  await expect(dialog(page)).toContainText("Closing it sets its balance to 0 today.");
  await button(dialog(page), "Close account").click();
  await closed(page.getByRole("dialog"));
  expect(await balanceOf(page, pune)).toBe(0);
  await expect(line(page)).toHaveCount(0);
  await button(main(page), `Reopen ${NAME}`).click();
  expect(await balanceOf(page, pune)).toBe(0);
  expect(await rowsOf(page, pune)).toBe(1);
});

test("it is offered nowhere else for payments, imports or dropped files", async ({ page }) => {
  await deposit(page, 200_000);
  await go(page, { kind: "transactions" });
  await button(main(page), "Add a payment").click();
  await expect(dialog(page).getByRole("combobox", { name: "Account" })).not.toContainText(NAME);
  await button(dialog(page), "Close").click();
  await closed(page.getByRole("dialog"));
  await button(row(page, "Green Basket").first(), /^Green Basket/i).first().click();
  await expect(dialog(page).getByRole("combobox", { name: "Account" })).not.toContainText(NAME);
  await button(dialog(page), "Close").click();
  await closed(page.getByRole("dialog"));

  await go(page, { kind: "import" });
  await choose(page, "june.pdf");
  const list = main(page).getByRole("combobox").first();
  await expect(list).toContainText("Everyday (USD)");
  await expect(list).not.toContainText(NAME);
  await button(main(page), "Add an account").click();
  await expect(dialog(page).getByRole("combobox", { name: "Kind" }).locator("option")).toHaveText(["Bank account", "Savings", "Credit card", "Cash"]);
});

test("with only a deposit, a payment asks for an account for payments first", async ({ page }) => {
  await start(page, { __mockEmpty: true });
  await deposit(page, 200_000);
  await go(page, { kind: "transactions" });
  await button(main(page), "Add a payment").click();
  await expect(dialog(page)).toContainText("First, your account");
  await expect(dialog(page).getByRole("combobox", { name: "Kind" }).locator("option")).toHaveText(["Bank account", "Savings", "Credit card", "Cash"]);
  await go(page, { kind: "first_start" });
  await expect(title(page)).toHaveText("Welcome to zanto");
  await expect(main(page)).not.toContainText(`The statements of ${NAME}`);
});

test("a refusal is shown as its text", async ({ page }) => {
  await answer(page, "finance_action", (done: any, asked: any) => {
    if (asked.name === "link_transfer") throw "Type both balances.";
    return done;
  });
  await transfer(page, "out");
  await dialog(page).getByRole("combobox", { name: "Which account?" }).selectOption({ index: 1 });
  await button(dialog(page), "Save as transfer").click();
  await expect(dialog(page).getByRole("alert")).toHaveText("Type both balances.");
});

test("long names and big amounts fit a narrow window", async ({ page }) => {
  const name = "Fixed deposit at the Pune Camp branch, renewed every year since 2019";
  await deposit(page, 9_876_543_210.5, "2026-11-01", name);
  await page.setViewportSize({ width: 720, height: 800 });
  for (const to of ["accounts", "overview"]) {
    await go(page, { kind: to });
    await expect(main(page).getByText(/9,876,543,210\.50|9,87,65,43,210\.50/).first()).toBeVisible();
    expect(await main(page).evaluate((m) => m.scrollWidth <= m.clientWidth), to).toBe(true);
  }
});
