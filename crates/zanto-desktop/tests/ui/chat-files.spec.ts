import { test, expect, type Page } from "@playwright/test";
import { load } from "./app";
import { button, chatColumn, start } from "./finance";

const ON = { assistant: { on: true, provider: "ollama", model: "mock-small" } };
const box = (page: Page) => page.getByRole("textbox", { name: "Message" });
const menu = (page: Page) => page.getByRole("navigation", { name: "Main menu" });

async function open(page: Page, set: object = {}) {
  await start(page, { __mockDelay: 0, __mockSettings: ON, ...set });
  await button(menu(page), "New chat").click();
}

test("a picked file goes with the message; a statement waits for a choice", async ({ page }) => {
  await open(page, { __mockFiles: ["/mock/notes.txt", "/mock/statement.csv"] });
  await button(page, "Attach a file").click();
  await page.getByRole("menuitem", { name: "Attach a file…" }).click();
  await box(page).fill("read these");
  await expect(button(page, "Send")).toBeDisabled();
  await box(page).press("Enter");
  await expect(box(page)).toHaveValue("read these");
  await button(page, "Let the assistant read it").click();
  await button(page, "Send").click();
  await expect(chatColumn(page)).toContainText("notes.txt");
  await expect(chatColumn(page)).toContainText("statement.csv");
  await expect(button(page, "Remove notes.txt")).toHaveCount(0);
});

test("a dropped picture can be removed, and the model that can't see it is named", async ({ page }) => {
  await open(page);
  await load(page);
  await page.evaluate(() => (window as any).app.emitDrop({ type: "drop", paths: ["/mock/cat.png"] }));
  await expect(page.getByText("This model can't see pictures.")).toBeVisible();
  await button(page, "Remove cat.png").click();
  await expect(button(page, "Look at cat.png")).toHaveCount(0);
});

test('"/" chooses a skill, and with no match Enter sends', async ({ page }) => {
  await open(page);
  await load(page);
  await page.evaluate(() => (window as any).app.ipc.writeSkill(null, "Haiku", "Short.", null));
  await box(page).fill("/hai");
  await expect(page.getByRole("option", { name: /Haiku/ })).toBeVisible();
  await box(page).press("Enter");
  await expect(box(page)).toHaveValue("");
  await expect(page.getByText("Skill: Haiku")).toBeVisible();
  await button(page, "Remove the skill").click();
  await expect(page.getByText("Skill: Haiku")).toHaveCount(0);
  await box(page).fill("/usr/bin");
  await expect(page.getByRole("listbox", { name: "Skills" })).toHaveCount(0);
  await box(page).press("Enter");
  await expect(chatColumn(page)).toContainText("/usr/bin");
});

test('"Hide amounts" also hides them in the cards of zanto', async ({ page }) => {
  await open(page, { __mockSettings: { ...ON, hideAmounts: true } });
  await box(page).fill("What did I buy?");
  await box(page).press("Enter");
  const card = page.getByRole("figure", { name: "Groceries" });
  await expect(card).toContainText("•••");
});

test('"Hide amounts" hides what zanto drew with "report"', async ({ page }) => {
  await open(page, { __mockSettings: { ...ON, hideAmounts: true } });
  await load(page);
  const data = { type: "bar", flat: true, labels: ["Rent"], series: [{ name: "Spent (USD)", values: [1450] }], currency: "USD", report: { show: "spending" } };
  await page.evaluate((content) => (window as any).app.ipc.saveLibrary({ title: "Spending", kind: "chart", content, chatId: null, origin: "app", asOf: null }), data);
  await button(menu(page), "Library").click();
  await page.getByText("Spending", { exact: true }).first().click();
  // The amount is hidden; the name and the bar stay.
  const item = page.getByRole("list", { name: "Spending" }).getByRole("listitem");
  await expect(item).toHaveText(/^\s*Rent\s*••• USD\s*$/);
  await expect(item.locator("[data-bar]")).toHaveCount(1);
  await expect(page.getByText(/1,?450/)).toHaveCount(0);
});

test('"Hide amounts" hides what the steps were given and found, and shows it again at once', async ({ page }) => {
  await open(page, { __mockSettings: { ...ON, hideAmounts: true } });
  await load(page);
  await box(page).fill("What did I buy?");
  await box(page).press("Enter");
  const column = chatColumn(page);
  // The name of the step stays.
  await column.locator("summary", { hasText: /Looked at \d+ payments/ }).click();
  await expect(column.getByText("Amounts are hidden.")).toBeVisible();
  await expect(column.getByText("Details")).toHaveCount(0);
  await expect(column.locator("pre")).toHaveCount(0);
  const hide = (on: boolean) => page.evaluate((v) => ((window as any).app.assistant.hideAmounts = v), on);
  await hide(false);
  await column.getByText("Details").click();
  await expect(column.locator("pre")).toContainText('"category": "Groceries"');
  await hide(true);
  await expect(column.locator("pre")).toHaveCount(0);
  await expect(column.getByText("Amounts are hidden.")).toBeVisible();
});

test('"Hide amounts" also hides what was answered to a form', async ({ page }) => {
  await open(page, { __mockSettings: { ...ON, hideAmounts: true } });
  await load(page);
  await box(page).fill("a form");
  await box(page).press("Enter");
  const form = page.getByRole("form", { name: "Question from the assistant" });
  await form.getByLabel("Account").selectOption("Everyday");
  await form.getByLabel("From").fill("2026-12-01");
  await button(form, "Send").click();
  await expect(chatColumn(page)).toContainText("You answered. Amounts are hidden.");
  await expect(chatColumn(page)).not.toContainText("Account: Everyday");
  await page.evaluate(() => ((window as any).app.assistant.hideAmounts = false));
  await expect(chatColumn(page)).toContainText("You answered: Account: Everyday · From: 1 Dec 2026");
});
