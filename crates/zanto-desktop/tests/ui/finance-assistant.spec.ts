import { test, expect, type Page } from "@playwright/test";
import { run } from "./app";
import { button, chatColumn, go, start, title, toast } from "./finance";

const ON = { assistant: { on: true, provider: "ollama", model: "mock-small" } };
const box = (page: Page) => page.getByRole("textbox", { name: "Message" });
const open = (page: Page, set: object = {}) => start(page, { __mockDelay: 0, __mockSettings: ON, ...set });

test("assistant off: no chat column and no suggestions", async ({ page }) => {
  await start(page);
  await expect(chatColumn(page)).toHaveCount(0);
  await expect(box(page)).toHaveCount(0);
  await go(page, { kind: "categories", section: "shops" });
  await expect(title(page)).toHaveText("Sort by shop");
  await expect(button(page, "Suggest categories")).toHaveCount(0);
});

test("a message beside a page carries its name, month and filters, never amounts", async ({ page }) => {
  await open(page);
  // One box, in the chat column: none under the pages.
  for (const kind of ["overview", "transactions", "accounts", "budgets", "import", "categories"]) {
    await go(page, { kind });
    await expect(box(page)).toHaveCount(1);
    await expect(page.locator("main").getByRole("textbox", { name: "Message" })).toHaveCount(0);
    // The page keeps the focus.
    await expect(box(page)).not.toBeFocused();
  }
  await go(page, { kind: "transactions", filter: { text: "12.50", categories: ["Groceries"], min: 5 } });
  await page.evaluate(() => {
    const { commands } = (window as any).app;
    const real = commands.send_message;
    (window as any).sent = [];
    commands.send_message = (a: any) => ((window as any).sent.push(a.lookingAt), real(a));
  });
  const send = async (text: string) => {
    await box(page).fill(text);
    await box(page).press("Enter");
    await expect(button(page, "Stop")).toHaveCount(0);
  };
  await send("What is this?");
  await expect(chatColumn(page)).toContainText("You bought groceries.");
  // The page stays beside the chat.
  await expect(title(page)).toHaveText("Transactions");
  // The next message of the same chat too, with the page as it is now.
  await go(page, { kind: "budgets", month: "2026-11" });
  await send("And this?");
  // Hidden, the page isn't beside the chat.
  await button(page, "Hide page").click();
  await send("And now?");
  expect(await page.evaluate(() => (window as any).sent)).toEqual([
    { page: "transactions", filter: { categories: ["Groceries"] } },
    { page: "budgets", month: "2026-11" },
    null,
  ]);
});

test("in one column, a question from a page is one switch away", async ({ page }) => {
  await open(page);
  await page.setViewportSize({ width: 900, height: 640 });
  await go(page, { kind: "transactions" });
  const show = page.getByRole("group", { name: "Show" });
  await expect(box(page)).toBeHidden();
  await button(show, "Chat").click();
  await expect(box(page)).toBeVisible();
  await expect(page.getByRole("table", { name: "Payments" })).toBeHidden();
  await button(show, "Page").click();
  await expect(page.getByRole("table", { name: "Payments" })).toBeVisible();
});

test("a chat table writes money with its decimals, and one payment as one", async ({ page }) => {
  await open(page);
  await page.evaluate(() => {
    const { commands } = (window as any).app;
    const real = commands.read_chat;
    commands.read_chat = (a: any) => {
      const read = real(a);
      const block = read.messages.flatMap((m: any) => m.blocks)[0];
      if (block) block.data = { ...block.data, total: 1, rows: [{ ...block.data.rows[0], amount: 4.5, direction: "out", currency: "EUR" }] };
      return read;
    };
  });
  await box(page).fill("What did I buy?");
  await box(page).press("Enter");
  await expect(chatColumn(page).getByRole("cell", { name: "−4.50", exact: true })).toBeVisible();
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

test("the line about the currency stands on its own line", async ({ page }) => {
  await open(page);
  await run(page, `
    import { emit } from "/src/lib/mock/event.ts";
    emit("ask", { id: "q1", chatId: null, turnId: null, waiting: 0, kind: "confirm", text: "Add this payment to Travel?\\nAdded: tea, out 4.60 EUR\\nYou wrote dollars.", yes: "Add", no: "Cancel" });
    window.app = { ...window.app };`);
  const text = page.getByRole("form", { name: "Question from the assistant" }).locator("p").first();
  await expect(text).toBeVisible();
  expect((await text.innerText()).split("\n")).toEqual(["Add this payment to Travel?", "Added: tea, out 4.60 EUR", "You wrote dollars."]);
});
