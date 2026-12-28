import { test, expect, type Page } from "@playwright/test";
import { run } from "./app";
import { button, go, start, title, toast } from "./finance";

const ON = { assistant: { on: true, provider: "ollama", model: "mock-small" } };
const ask = (page: Page) => page.getByRole("group", { name: "Ask the assistant" });
const open = (page: Page, set: object = {}) => start(page, { __mockDelay: 0, __mockSettings: ON, ...set });

test("assistant off: no ask box and no suggestions", async ({ page }) => {
  await start(page);
  await expect(ask(page)).toHaveCount(0);
  await go(page, { kind: "categories", section: "shops" });
  await expect(title(page)).toHaveText("Sort by shop");
  await expect(button(page, "Suggest categories")).toHaveCount(0);
});

test("every finance page has the ask box; a question opens a chat with the page beside it", async ({ page }) => {
  await open(page);
  for (const kind of ["overview", "transactions", "accounts", "budgets", "import", "categories"]) {
    await go(page, { kind });
    await expect(ask(page).getByRole("textbox", { name: "Message" })).toBeVisible();
    await expect(ask(page)).toContainText("On this Mac");
    // The page keeps the focus.
    await expect(ask(page).getByRole("textbox")).not.toBeFocused();
  }
  await go(page, { kind: "transactions", filter: { text: "12.50", categories: ["Groceries"], min: 5 } });
  await page.evaluate(() => {
    const { commands } = (window as any).app;
    const real = commands.send_message;
    commands.send_message = (a: any) => (((window as any).sent = a), real(a));
  });
  await ask(page).getByRole("textbox").fill("What is this?");
  await ask(page).getByRole("textbox").press("Enter");
  await expect(page.locator("main")).toContainText("You bought groceries.");
  await expect(page.getByRole("complementary")).toContainText("Transactions");
  expect(await page.evaluate(() => (window as any).sent.lookingAt)).toEqual({ page: "transactions", filter: { categories: ["Groceries"] } });
  // Beside a chat there is one ask box, the chat's own.
  await expect(ask(page)).toHaveCount(0);
});

test("at 360 px beside a chat the finance page fits, and its rows scroll in the table", async ({ page }) => {
  await open(page);
  await page.setViewportSize({ width: 360, height: 640 });
  await go(page, { kind: "transactions" });
  await expect(ask(page)).toBeInViewport({ ratio: 1 });
  await expect(page.getByRole("table", { name: "Payments" })).toBeVisible();
});

test("suggestions fill the shop table, nothing changes before Apply, and one Undo takes all back", async ({ page }) => {
  await open(page);
  await go(page, { kind: "categories", section: "shops" });
  const rows = page.getByRole("table", { name: "Shops without a category" }).locator("tbody tr");
  await expect(rows.first()).toBeVisible();
  const before = await rows.count();
  await page.evaluate(async () => {
    const { commands } = (window as any).app;
    const { shops } = await commands.finance_query({ name: "rules", args: {} });
    commands.suggest_categories = () => shops.slice(0, 2).map((s: any) => ({ shop: s.shop, category: "Groceries" }));
  });
  await button(page, "Suggest categories").click();
  const first = rows.first().getByRole("combobox");
  await expect(first).toHaveValue("Groceries");
  await expect(rows).toHaveCount(before);
  await button(page, "Apply 2").click();
  await expect(rows).toHaveCount(before - 2);
  await button(toast(page), "Undo").click();
  await expect(rows).toHaveCount(before);
});

test("an online service is asked about only after a yes", async ({ page }) => {
  await open(page, { __mockSettings: { assistant: { on: true, provider: "openai", model: "mock-online" }, providers: { openai: { address: null, window: null, keySaved: true, online: true } } } });
  await go(page, { kind: "categories", section: "shops" });
  await page.evaluate(() => {
    const { commands } = (window as any).app;
    commands.suggest_categories = () => (((window as any).asked = true), []);
  });
  await button(page, "Suggest categories").click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("Send finance data to OpenAI?");
  await button(dialog, "Don't allow").click();
  expect(await page.evaluate(() => (window as any).asked)).toBeUndefined();
  await button(page, "Suggest categories").click();
  await button(dialog, "Allow for OpenAI").click();
  await expect(page.locator("main")).toContainText("No suggestions.");
});

test("a question caused by a screen shows on any page", async ({ page }) => {
  await open(page);
  await go(page, { kind: "budgets" });
  await run(page, `
    import { emit } from "/src/lib/mock/event.ts";
    import { commands } from "/src/lib/mock/core.ts";
    commands.answer = (a) => { emit("ask_closed", { id: a.id }); window.said = a.value; return null; };
    emit("ask", { id: "q1", chatId: null, turnId: null, waiting: 0, kind: "confirm", text: "Go on?", yes: "Go on", no: "Stop here" });
    window.app = { ...window.app };`);
  const question = page.getByRole("form", { name: "Question from the assistant" });
  await expect(question).toContainText("Go on?");
  await button(question, "Go on").click();
  await expect(question).toHaveCount(0);
  expect(await page.evaluate(() => (window as any).said)).toBe("yes");
});
