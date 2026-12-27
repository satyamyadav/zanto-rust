import { test, expect } from "@playwright/test";
import { closed } from "./app";
import { answer, button, go, row, start, sumOfRows, title, toast } from "./finance";

const more = async (page: import("@playwright/test").Page, name: string, item: string) => {
  await button(page, `More for ${name}`).click();
  await page.getByRole("menuitem", { name: item }).click();
};
const card = (page: import("@playwright/test").Page, name: string) => page.getByRole("listitem").filter({ has: page.getByRole("heading", { name, exact: true }) });

test.beforeEach(({ page }) => start(page));

test.describe("Accounts", () => {
  test.beforeEach(async ({ page }) => {
    await go(page, { kind: "accounts" });
    await expect(card(page, "Everyday")).toBeVisible();
  });

  test("a balance opens the payments behind it", async ({ page }) => {
    await button(page, /^Blue card: you owe 196\.04 USD/).click();
    await expect(page.getByRole("list", { name: "Active filters" })).toContainText("from 15 Sep 2026");
    await expect(page.getByRole("list", { name: "Active filters" })).toContainText("Blue card");
    await expect.poll(() => sumOfRows(page)).not.toBe(0);
  });

  test("a balance typed today opens all payments, not an empty list", async ({ page }) => {
    await page.evaluate(() => (window as any).app.ipc.financeAction("save_account", { id: 1, name: "Everyday", type: "checking", currency: "USD", balance: { amount: 6000, date: "2026-12-20" } }));
    await expect(card(page, "Everyday")).toContainText("Your balance on 20 Dec 2026. No payment since");
    await button(page, /^Everyday: 6,000\.00 USD, show all payments/).click();
    await expect(row(page, "HARBOR DENTAL")).toBeVisible();
  });

  test("You owe is only for a card with a debt", async ({ page }) => {
    await expect(card(page, "Blue card")).toContainText("You owe 196.04 USD");
    await expect(card(page, "Wallet")).toContainText("−23.20 USD");
    await expect(page.getByText("You owe")).toHaveCount(1);
    await go(page, { kind: "overview" });
    await expect(page.getByText("You owe")).toHaveCount(1);
    await expect(page.getByText("−23.20 USD")).toBeVisible();
    // More was paid than owed.
    await page.evaluate(() => (window as any).app.ipc.financeAction("save_account", { id: 3, name: "Blue card", type: "credit", currency: "USD", balance: { amount: 12, date: "2026-12-20" } }));
    await expect(page.getByRole("button", { name: /^Blue card.*12\.00 USD/ })).toBeVisible();
    await expect(page.getByText("You owe")).toHaveCount(0);
    await go(page, { kind: "accounts" });
    await expect(card(page, "Blue card")).toContainText("12.00 USD");
    await expect(page.getByText("You owe")).toHaveCount(0);
  });

  test("a total with an unknown balance says so", async ({ page }) => {
    const all = page.getByRole("region", { name: "All accounts together" });
    // The dollars and everything together, not the euros.
    await expect(all.getByText("Not exact: the balance of Wallet is unknown")).toHaveCount(2);
    await go(page, { kind: "overview" });
    await expect(page.getByText("Not exact: the balance of Wallet is unknown")).toHaveCount(2);
  });

  test("the main currency is the one Rust says", async ({ page }) => {
    await go(page, { kind: "settings" });
    await answer(page, "finance_query", (a, q) => (q.name === "overview" ? { ...a, currencies: ["EUR", "USD"] } : q.name === "money_settings" ? { ...a, currency: null } : a));
    await go(page, { kind: "accounts" });
    await expect(page.getByRole("textbox", { name: "Rate of USD in EUR" })).toBeVisible();
  });

  test("add, a name that is taken, rename, balance", async ({ page }) => {
    await button(page, "Add an account").click();
    const sheet = page.getByRole("dialog", { name: "Add an account" });
    await expect(sheet.getByRole("combobox", { name: "Currency" })).toHaveValue("USD");
    await sheet.getByLabel("Name", { exact: true }).fill("everyday");
    await button(sheet, "Add").click();
    await expect(sheet.getByRole("alert")).toContainText('There is already an account "everyday".');
    await sheet.getByLabel("Name", { exact: true }).fill("Holiday jar");
    await sheet.getByRole("combobox", { name: "Kind" }).selectOption({ label: "Credit card" });
    await sheet.getByLabel("You owe").fill("25");
    await button(sheet, "Add").click();
    await expect(card(page, "Holiday jar")).toContainText("You owe 25.00 USD");
    await more(page, "Holiday jar", "Change…");
    await page.getByRole("dialog").getByLabel("Name", { exact: true }).fill("Travel card");
    await button(page.getByRole("dialog"), "Save").click();
    await expect(card(page, "Travel card")).toBeVisible();
    // What zanto expected is compared with what is typed.
    await more(page, "Everyday", "Change…");
    await page.getByRole("dialog").getByRole("textbox", { name: "Balance" }).fill("6000");
    await expect(page.getByRole("dialog")).toContainText("zanto expected 6,704.20, you typed 6,000.00. Your number is used.");
    await expect(page.getByRole("dialog").getByRole("combobox", { name: "Currency" })).toBeDisabled();
  });

  test("close and reopen: it still counts", async ({ page }) => {
    await more(page, "Rainy day", "Change…");
    await button(page.getByRole("dialog"), "Close account").click();
    await expect(page.getByRole("region", { name: "Closed accounts" })).toContainText("Rainy day");
    await expect(page.getByRole("region", { name: "All accounts together" })).toContainText("9,288.06 USD");
    await button(page, "Reopen Rainy day").click();
    await expect(page.getByRole("region", { name: "Closed accounts" })).toHaveCount(0);
  });

  test("rates: a typed one adds everything up, a wrong one is refused, an empty one is removed", async ({ page }) => {
    const all = page.getByRole("region", { name: "All accounts together" });
    const rate = page.getByRole("textbox", { name: "Rate of EUR in USD" });
    await rate.fill("2");
    await rate.blur();
    await expect(all).toContainText("10,224.06 USD");
    await rate.fill("-1");
    await rate.blur();
    await expect(page.getByText("Type a number above 0, for example 1.08.")).toBeVisible();
    await expect(all).toContainText("10,224.06 USD");
    await rate.fill("0");
    await rate.blur();
    await expect(page.getByText("Type a number above 0, for example 1.08.")).toBeVisible();
    await expect(all).toContainText("10,224.06 USD");
    // A thousand stays a thousand, as in amounts.
    await rate.fill("1,380");
    await rate.blur();
    await expect(rate).toHaveValue("1380");
    await rate.fill("0,925");
    await rate.blur();
    await expect(rate).toHaveValue("0.925");
    await rate.fill("");
    await rate.blur();
    await expect(all).not.toContainText("at your rates");
  });

  test("a statement that says something else is decided", async ({ page }) => {
    await expect(card(page, "Euro account")).toContainText("Your typed balance for 10 Dec 2026 is 500.00 EUR. euro-december.csv says 480.00 EUR.");
    await button(card(page, "Euro account"), "Use the statement").click();
    await expect(card(page, "Euro account")).not.toContainText("says 480.00");
    await expect(card(page, "Euro account")).toContainText("448.00 EUR");
  });

  test("import for one account", async ({ page }) => {
    await more(page, "Blue card", "Import a statement");
    await expect(page.getByText("Drop the statements of Blue card here.")).toBeVisible();
  });
});

test.describe("Budgets and goals", () => {
  test.beforeEach(async ({ page }) => {
    await go(page, { kind: "budgets" });
    await expect(button(page, "More for Groceries")).toBeVisible();
  });

  test("a budget opens its payments, is changed in place, and removed", async ({ page }) => {
    await button(page, /^Groceries: 128\.70 USD of 300\.00 USD/).click();
    await expect.poll(() => sumOfRows(page)).toBe(-128.7);
    await page.keyboard.press("ControlOrMeta+[");
    await more(page, "Groceries", "Change the amount");
    const limit = page.getByRole("textbox", { name: "At most in a month for Groceries" });
    await expect(limit).toBeFocused();
    await limit.fill("100");
    await page.keyboard.press("Enter");
    await expect(page.getByText("28.70 USD over")).toBeVisible();
    await more(page, "Groceries", "Remove budget");
    await expect(button(page, "More for Groceries")).toHaveCount(0);
    await button(toast(page), "Undo").click();
    await expect(button(page, "More for Groceries")).toBeVisible();
  });

  test("the numbers keep their month if another one can't be loaded", async ({ page }) => {
    await answer(page, "finance_query", (a, q) => {
      if (q.args.month === "2026-11") throw "The disk is full.";
      return a;
    });
    for (const [kind, name] of [["budgets", "Budgets in"], ["overview", "Numbers of"]]) {
      await go(page, { kind });
      const month = page.getByRole("combobox", { name: "Month" });
      await month.selectOption("2026-11");
      await expect(page.getByRole("alert")).toContainText("The disk is full.");
      await expect(page.getByRole("region", { name: `${name} December 2026` })).toBeVisible();
      await expect(month).toHaveValue("2026-12");
    }
  });

  test("a typed limit survives another page", async ({ page }) => {
    await more(page, "Groceries", "Change the amount");
    const limit = page.getByRole("textbox", { name: "At most in a month for Groceries" });
    await limit.fill("123");
    await go(page, { kind: "accounts" });
    await expect(title(page)).toHaveText("Accounts");
    await go(page, { kind: "budgets" });
    await expect(limit).toHaveValue("123");
    await expect(limit).not.toBeFocused();
    await limit.press("Escape");
    await expect(limit).toHaveCount(0);
    await go(page, { kind: "accounts" });
    await go(page, { kind: "budgets" });
    await expect(button(page, "More for Groceries")).toBeVisible();
    await expect(limit).toHaveCount(0);
  });

  test("after removing one, the focus is on the next, then on the title", async ({ page }) => {
    const remove = async (name: string) => {
      await button(page, `More for ${name}`).focus();
      await page.keyboard.press("Enter");
      await page.getByRole("menuitem", { name: "Remove budget" }).click();
      await expect(button(page, `More for ${name}`)).toHaveCount(0);
    };
    const names = await page.getByRole("region", { name: "Budgets in December 2026" }).getByRole("button", { name: /^More for/ }).evaluateAll((all) => all.map((b) => b.getAttribute("aria-label")!.slice(9)));
    expect(names.length).toBeGreaterThan(2);
    await remove(names[0]);
    await expect(page.locator(":focus")).toContainText(names[1]);
    for (const name of names.slice(1)) await remove(name);
    await expect(title(page)).toBeFocused();
  });

  test("a suggestion becomes a budget", async ({ page }) => {
    await button(page, /^Utilities 65\.45 USD/).click();
    const sheet = page.getByRole("dialog", { name: "Add a budget" });
    await expect(sheet.getByRole("combobox", { name: "Category" })).toHaveValue("Utilities");
    await expect(sheet.getByLabel("At most in a month (USD)")).toHaveValue("65.45");
    // What has a budget already isn't offered again.
    await expect(sheet.getByRole("option", { name: "Groceries" })).toHaveCount(0);
    await button(sheet, "Add").click();
    await expect(button(page, "More for Utilities")).toBeVisible();
  });

  test("a second goal for one account isn't possible, and says why", async ({ page }) => {
    await button(page, "Add a goal").click();
    const sheet = page.getByRole("dialog", { name: "Add a goal" });
    await sheet.getByLabel("Name", { exact: true }).fill("Bicycle");
    await sheet.getByLabel("How much do you need (USD)").fill("900");
    const account = sheet.getByRole("combobox", { name: "In which account do you save?" });
    await account.selectOption({ label: "Rainy day" });
    await expect(sheet.getByRole("alert")).toContainText('This account already has the goal "Safety net".');
    await expect(button(sheet, "Add")).toBeDisabled();
    await account.selectOption({ label: "Everyday" });
    await button(sheet, "Add").click();
    await expect(button(page, "More for Bicycle")).toBeVisible();
    await expect(page.getByText("Reached")).toBeVisible();
  });
});

test.describe("Categories and rules", () => {
  test.beforeEach(async ({ page }) => {
    await go(page, { kind: "categories" });
    await expect(button(page, "More for Shopping")).toBeVisible();
  });

  test("add, a name that is taken, rename", async ({ page }) => {
    await button(page, "Add a category").click();
    const sheet = page.getByRole("dialog");
    await sheet.getByLabel("Name", { exact: true }).fill("groceries");
    await button(sheet, "Add").click();
    await expect(sheet.getByRole("alert")).toContainText('There is already a category "groceries".');
    await sheet.getByLabel("Name", { exact: true }).fill("Pets");
    await button(sheet, "Add").click();
    await expect(button(page, "More for Pets")).toBeVisible();
    await more(page, "Pets", "Rename…");
    await sheet.getByLabel("Name", { exact: true }).fill("Cat");
    await button(sheet, "Save").click();
    await expect(button(page, "More for Cat")).toBeVisible();
  });

  test("merge and delete name the numbers first", async ({ page }) => {
    await more(page, "Shopping", "Merge into another…");
    const sheet = page.getByRole("dialog", { name: "Merge Shopping" });
    await expect(sheet.getByRole("option", { name: "Salary" })).toHaveCount(0);
    await sheet.getByRole("combobox").selectOption({ label: "Fun" });
    await button(sheet, "Merge").click();
    const question = page.getByRole("dialog", { name: "Merge Shopping into Fun?" });
    await expect(question).toContainText("5 payments and 0 rules move to Fun. The budget of Shopping goes away, the one of Fun stays.");
    // No: the sheet is still there, with the choice, and without an error.
    await button(question, "Cancel").click();
    await closed(question);
    await expect(sheet.getByRole("combobox")).not.toHaveValue("");
    await expect(sheet.getByRole("alert")).toHaveCount(0);
    await button(sheet, "Merge").click();
    await button(question, "Merge").click();
    await expect(button(page, "More for Shopping")).toHaveCount(0);
    await expect(button(page, "10 payments in Fun")).toBeVisible();
    await more(page, "Groceries", "Delete…");
    const del = page.getByRole("dialog", { name: "Delete Groceries?" });
    await expect(del).toContainText("9 payments will have no category. The payments themselves stay. It also deletes its budget and 1 rule.");
    await button(del, "Delete Groceries").click();
    await button(toast(page), "Undo").click();
    await expect(button(page, "9 payments in Groceries")).toBeVisible();
  });

  test("a rule asks before it changes older payments", async ({ page }) => {
    await button(page, "Add a rule").click();
    const sheet = page.getByRole("dialog", { name: "Add a rule" });
    await sheet.getByLabel("Name contains").fill("kiosk");
    await sheet.getByRole("combobox", { name: "Category" }).selectOption("Fun");
    await button(sheet, "Add").click();
    await button(page.getByRole("dialog", { name: "Also change 2 older payments?" }), "Change 2 older payments").click();
    await button(page, "2 payments with kiosk").click();
    await expect(page.getByRole("combobox", { name: "Category of Corner kiosk", exact: true })).toHaveValue("Fun");
    await button(toast(page), "Undo").click();
    await expect(page.getByRole("combobox", { name: "Category of Corner kiosk", exact: true })).toHaveValue("");
    await go(page, { kind: "categories" });
    await expect(button(page, "More for kiosk")).toHaveCount(0);
  });

  test("a rule is deleted: the focus goes on", async ({ page }) => {
    const rules = page.locator("section").filter({ has: page.getByRole("heading", { name: "Rules" }) });
    const count = await rules.getByRole("listitem").count();
    expect(count).toBeGreaterThan(0);
    for (let left = count - 1; left >= 0; left--) {
      await rules.getByRole("button", { name: /^More for/ }).first().focus();
      await page.keyboard.press("Enter");
      await page.getByRole("menuitem", { name: "Delete rule" }).click();
      await expect(rules.getByRole("listitem")).toHaveCount(left);
      await expect(left ? rules.getByRole("listitem").first() : rules.getByRole("heading", { name: "Rules" })).toBeFocused();
    }
  });

  test("Sort by shop asks if the text also fits other shops, or many payments", async ({ page }) => {
    await page.evaluate(async () => {
      const { ipc } = (window as any).app;
      const add = (name: string) => ipc.financeAction("add_transaction", { accountId: 1, direction: "out", name, amount: 5, date: "2026-12-19" });
      await add("GO");
      for (let i = 0; i < 25; i++) await add(`MANGO STORE ${i}`);
    });
    await button(page, "Sort by shop").click();
    const go1 = page.getByRole("combobox", { name: "Category for GO", exact: true });
    await go1.selectOption("Fun");
    const question = page.getByRole("dialog", { name: "Move 26 payments to Fun?" });
    await expect(question).toContainText('Only 1 of them is from GO. The others also have "go" in their name.');
    await expect(toast(page)).toHaveCount(0);
    await button(question, "Cancel").click();
    await closed(question);
    // Nothing happened, not even the rule.
    await expect(go1).toHaveValue("");
    const rules = await page.evaluate(async () => (await (window as any).app.ipc.financeQuery("rules")).rules.map((r: any) => r.contains));
    expect(rules).not.toContain("go");
    // More than 20 of its own.
    await page.getByRole("combobox", { name: /^Category for MANGO STORE/ }).selectOption("Shopping");
    const many = page.getByRole("dialog", { name: "Move 25 payments to Shopping?" });
    await button(many, "Change 25 payments").click();
    await expect(toast(page)).toContainText("is always Shopping from now on, with 25 payments");
    // Now only its own is left.
    await go1.selectOption("Fun");
    await expect(toast(page)).toContainText("GO is always Fun from now on, with 1 payment");
  });

  test("Sort by shop: one choice per shop, the focus goes on, until nothing is left", async ({ page }) => {
    await button(page, "Sort by shop").click();
    await expect(title(page)).toHaveText("Sort by shop");
    const choices = page.getByRole("combobox");
    await expect(choices).toHaveCount(2);
    await choices.first().focus();
    await choices.first().selectOption("Fees");
    await expect(choices).toHaveCount(1);
    await expect(choices.first()).toBeFocused();
    await choices.first().selectOption("Fun");
    await expect(page.getByText("Every payment has a category.")).toBeVisible();
    await go(page, { kind: "transactions", filter: { text: "kiosk" } });
    await expect(row(page, "CORNER KIOSK 77").getByRole("combobox")).toHaveValue("Fun");
  });
});
