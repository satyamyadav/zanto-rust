import { test, expect } from "@playwright/test";
import { button, go, row, start, sumOfRows, title, toast } from "./finance";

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
    await expect(page.getByRole("list", { name: "Active filters" })).toContainText("from 16 Sep 2026");
    await expect(page.getByRole("list", { name: "Active filters" })).toContainText("Blue card");
    await expect.poll(() => sumOfRows(page)).not.toBe(0);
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
