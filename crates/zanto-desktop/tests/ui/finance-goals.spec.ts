import { test, expect, type Page } from "@playwright/test";
import { closed } from "./app";
import { button, go, start, toast } from "./finance";

// A goal on an account whose balance nobody knows, and what follows typing it. The mock's day is 20 December 2026.

const main = (page: Page) => page.getByRole("main");
const dialog = (page: Page) => page.getByRole("dialog").last();
const action = (page: Page, name: string, args: object) => page.evaluate(([n, a]) => (window as any).app.ipc.financeAction(n, a), [name, args] as const);
const goals = (page: Page) => main(page).getByRole("heading", { name: "Goals" }).locator("xpath=ancestor::section[1]");
const goal = (page: Page, name: string) => goals(page).getByRole("listitem").filter({ has: page.getByText(name, { exact: true }) });
const card = (page: Page, name: string) => main(page).getByRole("listitem").filter({ has: page.getByRole("heading", { name, exact: true }) });

/** An account without a balance. */
const account = async (page: Page, type: string, name = "Nest egg"): Promise<number> => (await action(page, "save_account", { name, type, currency: "USD" })).id;
const addGoal = (page: Page, accountId: number, kind = "savings", targetDate: string | null = "2027-06-30") =>
  action(page, "save_goal", { name: "House", kind, accountId, target: 500_000, targetDate });

test.beforeEach(async ({ page }) => {
  await start(page);
  await go(page, { kind: "accounts" });
});

for (const [type, field] of [["checking", "Balance"], ["investment", "What it is worth (USD)"]] as const) {
  for (const kind of ["savings", "debt"] as const) {
    test(`${kind} on a ${type} account without a balance shows no progress, until it is typed`, async ({ page }) => {
      await addGoal(page, await account(page, type), kind);
      await go(page, { kind: "budgets" });
      const house = goal(page, "House");
      await expect(house).toContainText(`${kind === "debt" ? "To pay off" : "To save"}: 500,000.00 USD by 30 Jun 2027.`);
      await expect(house).toContainText("The balance of Nest egg is unknown. Type it to see how far you are.");
      await expect(house).not.toContainText(/%|Reached|saved of|paid off of|a month|to go|missing|0\.00 USD(?! by)/);
      await expect(house.getByRole("progressbar")).toHaveCount(0);

      await button(house, "Type the balance of Nest egg").click();
      await dialog(page).getByRole("textbox", { name: field }).fill(kind === "debt" ? "-100" : "100");
      await button(dialog(page), "Save").click();
      await closed(page.getByRole("dialog"));
      await expect(house).toContainText(kind === "debt" ? "paid off of 500,000.00 USD" : "100.00 USD saved of 500,000.00 USD");
      await expect(house).not.toContainText("unknown");
      // The button is gone: the focus is on the card's menu.
      await expect(button(house, "More for House")).toBeFocused();
    });
  }
}

test("by keyboard alone, the focus ends on the goal's menu", async ({ page }) => {
  await addGoal(page, await account(page, "investment"));
  await go(page, { kind: "budgets" });
  await button(goal(page, "House"), "Type the balance of Nest egg").press("Enter");
  const worth = dialog(page).getByRole("textbox", { name: "What it is worth (USD)" });
  await worth.fill("100");
  await worth.press("Enter");
  await closed(page.getByRole("dialog"));
  await expect(button(goal(page, "House"), "More for House")).toBeFocused();
});

for (const [type, field] of [["checking", "Balance"], ["investment", "What it is worth (USD)"]] as const) {
  test(`the first balance from the card of a ${type} account leaves the focus on its menu`, async ({ page }) => {
    await account(page, type);
    const mine = card(page, "Nest egg");
    await button(mine, "Type the balance of Nest egg").press("Enter");
    await dialog(page).getByRole("textbox", { name: field }).fill("100");
    await dialog(page).getByRole("textbox", { name: field }).press("Enter");
    await closed(page.getByRole("dialog"));
    await expect(button(mine, "Type the balance of Nest egg")).toHaveCount(0);
    await expect(button(mine, "More for Nest egg")).toBeFocused();
  });
}

test("a debt doesn't start from payments added up", async ({ page }) => {
  const id = await account(page, "credit", "New card");
  await action(page, "add_transaction", { accountId: id, direction: "out", name: "Shoes", amount: 80, date: "2026-12-19" });
  await go(page, { kind: "budgets" });
  await button(main(page), "Add a goal").click();
  await dialog(page).getByRole("combobox", { name: "What do you want to do?" }).selectOption("debt");
  await dialog(page).getByRole("combobox", { name: "Which account is the debt in?" }).selectOption({ label: "New card" });
  await expect(dialog(page).getByRole("textbox", { name: "What you owed at the start (USD)" })).toHaveValue("");
});

test("adding a deposit without a balance, the day doesn't matter", async ({ page }) => {
  await button(main(page), "Add an account").click();
  const sheet = dialog(page);
  await sheet.getByRole("textbox", { name: "Name" }).fill("Nest egg");
  await sheet.getByRole("combobox", { name: "Kind" }).selectOption("Deposit or investment");
  await sheet.getByLabel("On", { exact: true }).fill("2026-12-21");
  await expect(sheet.getByRole("alert")).toHaveCount(0);
  await expect(button(sheet, "Add")).toBeEnabled();
  await sheet.getByRole("textbox", { name: "What it is worth" }).fill("5");
  await expect(sheet.getByRole("alert")).toHaveText("This day is still to come.");
  await expect(button(sheet, "Add")).toBeDisabled();
  await sheet.getByRole("textbox", { name: "What it is worth" }).fill("");
  await button(sheet, "Add").click();
  await closed(page.getByRole("dialog"));
  await expect(card(page, "Nest egg")).toContainText("No balance yet.");
});

test("a balance for an earlier day says that the latest one stays", async ({ page }) => {
  await action(page, "save_account", { name: "Nest egg", type: "investment", currency: "USD", balance: { amount: 200, date: "2026-11-01" } });
  await button(main(page), "More for Nest egg").click();
  await page.getByRole("menuitem", { name: "Change balance…" }).click();
  await dialog(page).getByRole("textbox", { name: "What it is worth (USD)" }).fill("100");
  await dialog(page).getByLabel("On", { exact: true }).fill("2026-03-03");
  await button(dialog(page), "Save").click();
  await closed(page.getByRole("dialog"));
  await expect(toast(page)).toContainText("Saved the balance of Nest egg on 3 Mar 2026. Its latest balance is still the one of 1 Nov 2026.");
  await expect(card(page, "Nest egg")).toContainText("200.00 USD");
});
