import { test, expect } from "@playwright/test";

test("a small window scrolls down, and the tabs sideways", async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 500 });
  await page.goto("/");
  await expect(page.getByText("Safe to spend")).toBeVisible();
  const scrolls = (selector: string, side: "Width" | "Height") =>
    page.locator(selector).evaluate((el, s) => {
      const overflow = getComputedStyle(el)[s === "Width" ? "overflowX" : "overflowY"];
      return overflow === "auto" && el[`scroll${s}`] > el[`client${s}`];
    }, side);
  expect(await scrolls("main", "Height")).toBe(true);
  expect(await scrolls("[role=tablist]", "Width")).toBe(true);
});

// The assistant comes back in phase 3; until then nothing may lead to it.
test("nothing points to an assistant", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByText("Safe to spend")).toBeVisible();
  for (const tab of ["Dashboard", "Transactions", "Accounts", "Import"]) {
    await page.getByRole("tab", { name: tab }).click();
    await expect(page.locator("main")).not.toContainText(/\b(AI|ask|chat|assistant|auto-categorize)\b/i);
    await expect(page.getByRole("button", { name: /\bAI\b|ask|chat/i })).toHaveCount(0);
  }
});

// Saving any account used to overwrite every opening balance with the current balance (or 0).
test("adding an account leaves other opening balances unchanged", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("tab", { name: "Accounts" }).click();

  await page.getByRole("button", { name: "Account", exact: true }).click();
  await page.getByLabel("Name", { exact: true }).fill("Savings");
  await page.getByLabel("Opening balance").fill("50");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByText("Savings", { exact: true })).toBeVisible();

  await page.getByRole("button", { name: "Edit", exact: true }).click();
  await page.getByRole("button", { name: "Edit account" }).first().click();
  await expect(page.getByLabel("Opening balance")).toHaveValue("1200");
});

test("accounts: currencies are totalled apart, renaming leaves no copy, errors show", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("tab", { name: "Accounts" }).click();
  const save = page.getByRole("button", { name: "Save", exact: true });

  await page.getByRole("button", { name: "Account", exact: true }).click();
  await page.getByLabel("Name", { exact: true }).fill("Visa");
  await page.getByLabel("Currency").selectOption("INR");
  await page.getByLabel("Opening balance").fill("50");
  await save.click();
  await expect(page.getByRole("alert")).toContainText("already exists");
  await page.getByLabel("Name", { exact: true }).fill("Mumbai");
  await save.click();

  // Once on the account's card, once as its own net worth line.
  await expect(page.getByText("₹50.00")).toHaveCount(2);
  // One total only with a rate the user typed.
  await expect(page.getByText(/All together/)).toHaveCount(0);
  await page.getByLabel("Rate of INR").fill("0.04");
  await page.getByLabel("Rate of INR").blur();
  await expect(page.getByText(/All together: about AED/)).toBeVisible();

  await page.getByRole("button", { name: "Edit", exact: true }).click();
  await page.getByRole("button", { name: "Edit account" }).first().click();
  await page.getByLabel("Name", { exact: true }).fill("Main bank");
  await save.click();
  await expect(page.getByText("Main bank", { exact: true })).toBeVisible();
  await expect(page.getByText("Checking", { exact: true })).toHaveCount(0);
});
