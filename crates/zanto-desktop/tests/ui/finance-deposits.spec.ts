import { test, expect, type Page } from "@playwright/test";
import { closed } from "./app";
import { answer, button, choose, go, row, start, title, toast } from "./finance";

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
  await expect(page.getByRole("menuitem")).toHaveText(["Change balance…", "Change…"]);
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
  const old = `Includes ${NAME} as of 1 Nov 2026.`;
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

test("a transfer to it asks for no amount, and then for its new balance", async ({ page }) => {
  await deposit(page, 200_000);
  await transfer(page, "out");
  const sheet = dialog(page);
  await sheet.getByRole("combobox", { name: "Which account?" }).selectOption(`${NAME} (INR)`);
  await expect(sheet.getByRole("textbox")).toHaveCount(0);
  await expect(sheet).toContainText("You type its balance yourself");
  await expect(sheet).not.toContainText("zanto adds the other side there");
  await button(sheet, "Save as transfer").click();
  await expect(dialog(page)).toContainText(`Now type the new balance of ${NAME}.`);
  await expect(dialog(page)).toContainText("zanto doesn't change it by itself. Until that balance includes this money, your total is too low.");
  await button(dialog(page), "Type the balance").click();
  await expect(dialog(page)).toContainText("Last: 200,000.00 INR on 20 Dec 2026");
  await dialog(page).getByRole("textbox", { name: /What it is worth/ }).fill("283000");
  await button(dialog(page), "Save").click();
  await closed(page.getByRole("dialog"));
  expect((await ask(page, "accounts")).accounts.at(-1)).toMatchObject({ name: NAME, balance: 283_000 });

  // The payment says nothing that isn't so.
  await button(row(page, "NEFT TD"), "NEFT TD 4471").click();
  await expect(dialog(page)).toContainText("A transfer with no payment on the other side.");
  await expect(dialog(page)).not.toContainText("isn't in zanto");
});

test("money back from it: the total is too high until typed, and Later leaves it", async ({ page }) => {
  await deposit(page, 200_000);
  await transfer(page, "in");
  await dialog(page).getByRole("combobox", { name: "Which account?" }).selectOption(`${NAME} (INR)`);
  await button(dialog(page), "Save as transfer").click();
  await expect(dialog(page)).toContainText("Until this money is taken off that balance, your total is too high.");
  await button(dialog(page), "Later").click();
  await closed(page.getByRole("dialog"));
  await expect(row(page, "NEFT TD")).toContainText("Transfer");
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
