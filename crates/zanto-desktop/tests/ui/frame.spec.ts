import { test, expect, type Page } from "@playwright/test";
import { load } from "./app";
import { bar, button, chatColumn, choose, go, start } from "./finance";

const menu = (page: Page) => page.getByRole("navigation", { name: "Main menu" });
const main = (page: Page) => page.locator("main");
const mainTitle = (page: Page) => main(page).getByRole("heading", { level: 1 });
const chatTitle = (page: Page) => chatColumn(page).getByRole("heading", { level: 2 }).first();
const message = (page: Page) => page.getByRole("textbox", { name: "Message" });
const switcher = (page: Page) => page.getByRole("group", { name: "Show" });
/** The ids of the chats in the list, from the top. */
let ids: string[] = [];
const chat = (n: number | null) => ({ kind: "chat", chatId: n && ids[n - 1] });
const thread = (page: Page, n: number) => menu(page).getByRole("region", { name: "Chats" }).getByRole("listitem").nth(n - 1).getByRole("button").first();
const openBeside = (page: Page, n: number | null, to: object) =>
  page.evaluate(([id, to]) => (window as any).app.nav.openBeside(id, to), [chat(n).chatId, to] as const);

/** With the assistant on, as after its setup, and 24 chats. */
async function on(page: Page, size = { width: 1200, height: 780 }) {
  // The 24 chats are all answered first: seconds here, and several times that on a slow computer.
  test.slow();
  await page.setViewportSize(size);
  await start(page, { __mockDelay: 0, __mockSettings: { assistant: { on: true, provider: "ollama", model: "mock-small" } } });
  ids = await page.evaluate(() => {
    const { commands } = (window as any).app;
    const made: string[] = [];
    // The newest is on top, so the first is made last.
    for (let n = 24; n > 0; n--) made.unshift(commands.send_message({ chatId: null, text: `Chat ${n}`, attachments: [] }).chatId);
    return made;
  });
  await expect(thread(page, 24)).toBeAttached();
  await expect(menu(page).getByTitle("answering")).toHaveCount(0, { timeout: 60_000 });
}
const width = (column: ReturnType<typeof chatColumn>) => column.evaluate((el) => el.getBoundingClientRect().width);

test("the menu with the assistant on: its order, and only the chats scroll", async ({ page }) => {
  await on(page, { width: 900, height: 600 });
  const names = await menu(page).getByRole("button").allInnerTexts();
  expect(names.filter((n) => !/^(\s*)$/.test(n)).slice(0, 7).map((n) => n.split("\n")[0])).toEqual(["New chat", "Overview", "Transactions", "Accounts", "Budgets", "Import", "Library"]);
  expect(names.at(-1)).toBe("Settings");
  await expect(menu(page)).not.toContainText("Turn on the assistant");
  await thread(page, 24).scrollIntoViewIfNeeded();
  for (const name of ["New chat", "Library", "Settings"]) await expect(button(menu(page), name)).toBeInViewport({ ratio: 1 });
  expect(await menu(page).evaluate((el) => el.scrollHeight - el.clientHeight)).toBe(0);
  await page.setViewportSize({ width: 1200, height: 600 });
  // The chat list changes the chat column, the menu the app column. Neither clears the other.
  await button(menu(page), "Library").click();
  await thread(page, 24).click();
  await expect(chatTitle(page)).toHaveText(await thread(page, 24).innerText());
  await expect(mainTitle(page)).toHaveText("Library");
  await expect(thread(page, 24)).toHaveAttribute("aria-current", "true");
  await button(menu(page), "Budgets").click();
  await expect(chatTitle(page)).toHaveText(await thread(page, 24).innerText());
  await button(menu(page), "New chat").click();
  await expect(chatTitle(page)).toHaveText("New chat");
  await expect(mainTitle(page)).toHaveText("Budgets");
  await page.keyboard.press("ControlOrMeta+b");
  await expect(menu(page).getByRole("region", { name: "Chats" })).toHaveCount(0);
  await expect(button(menu(page), "New chat")).toBeVisible();
});

test("with the assistant off, one line leads to its setup", async ({ page }) => {
  await start(page);
  // The mock has two saved things.
  await expect(button(menu(page), "Library")).toBeVisible();
  await page.evaluate(() => ((window as any).app.assistant.saved = 0));
  for (const name of ["New chat", "Library"]) await expect(button(menu(page), name)).toHaveCount(0);
  await expect(menu(page).getByRole("region", { name: "Chats" })).toHaveCount(0);
  await button(menu(page), "Turn on the assistant").click();
  await expect(mainTitle(page)).toHaveText("Turn on the assistant");
  await expect(chatColumn(page)).toHaveCount(0);
  // What was saved from chats stays within reach.
  await page.evaluate(() => ((window as any).app.assistant.saved = 1));
  await expect(button(menu(page), "Library")).toBeVisible();
});

test("a message being written stays with its chat, also over page changes", async ({ page }) => {
  await on(page);
  await button(menu(page), "New chat").click();
  await expect(message(page)).toBeFocused();
  await page.keyboard.type("for a new chat");
  await thread(page, 1).click();
  await expect(message(page)).toHaveValue("");
  await expect(message(page)).toBeFocused();
  await page.keyboard.type("for the first");
  await thread(page, 2).click();
  await expect(message(page)).toHaveValue("");
  await thread(page, 1).click();
  await expect(message(page)).toHaveValue("for the first");
  await button(menu(page), "Budgets").click();
  await expect(mainTitle(page)).toHaveText("Budgets");
  await expect(message(page)).toHaveValue("for the first");
  await button(menu(page), "New chat").click();
  await expect(message(page)).toHaveValue("for a new chat");
});

test("what a chat opens shows in the app column, with a way back", async ({ page }) => {
  await on(page);
  await go(page, chat(1));
  const talk = await chatTitle(page).innerText();
  await expect(button(page, "Previous page")).toHaveCount(0);
  await openBeside(page, 1, { kind: "budgets" });
  await expect(mainTitle(page)).toHaveText("Budgets");
  await expect(chatTitle(page)).toHaveText(talk);
  expect(await page.evaluate(() => [...document.querySelectorAll("[id]")].map((e) => e.id).filter((id, i, all) => all.indexOf(id) !== i))).toEqual([]);
  await button(page, "Previous page").click();
  await expect(mainTitle(page)).toHaveText("Overview");
  // A chat that isn't in view keeps the page for later.
  await openBeside(page, 3, { kind: "import" });
  await expect(mainTitle(page)).toHaveText("Overview");
  await thread(page, 3).click();
  await expect(mainTitle(page)).toHaveText("Import");
  // Another chat doesn't clear it.
  await thread(page, 2).click();
  await expect(mainTitle(page)).toHaveText("Import");
});

test("the assistant opening a page doesn't take the focus from who is writing", async ({ page }) => {
  await on(page);
  await go(page, chat(1));
  await message(page).fill("half a sen");
  await openBeside(page, 1, { kind: "overview", month: "2026-11" });
  await expect(mainTitle(page)).toHaveText("Overview");
  await expect(message(page)).toBeFocused();
  await expect(message(page)).toHaveValue("half a sen");
});

test("each column can be hidden and shown, and stays hidden", async ({ page }) => {
  await on(page);
  await go(page, chat(1));
  await message(page).fill("kept");
  await button(menu(page), "Hide chat").click();
  await expect(chatColumn(page)).toBeHidden();
  await expect(mainTitle(page)).toBeVisible();
  await expect.poll(() => width(main(page))).toBe(1200 - 232);
  // A chat from the list brings it back.
  await thread(page, 1).click();
  await expect(chatColumn(page)).toBeVisible();
  await expect(message(page)).toHaveValue("kept");
  await button(menu(page), "Hide page").click();
  await expect(main(page)).toBeHidden();
  await expect.poll(() => width(chatColumn(page))).toBe(1200 - 232);
  await page.reload();
  await load(page);
  await expect(button(menu(page), "Show page")).toBeVisible();
  await expect(main(page)).toBeHidden();
  // And so does the menu, for the page.
  await button(menu(page), "Budgets").click();
  await expect(mainTitle(page)).toHaveText("Budgets");
});

test("the chat column: 420 px at first, by mouse and keys from 360 px to half, and remembered", async ({ page }) => {
  await on(page, { width: 1700, height: 780 });
  const room = 1700 - 232;
  const column = () => width(chatColumn(page));
  await expect.poll(column).toBe(420);
  const separator = page.getByRole("separator", { name: "Width of the chat" });
  const drag = async (to: number) => {
    const { x } = (await separator.boundingBox())!;
    await page.mouse.move(x + 3, 300);
    await page.mouse.down();
    await page.mouse.move(to, 320, { steps: 4 });
    await page.mouse.up();
  };
  await drag(1600);
  await expect.poll(column).toBe(room / 2);
  await drag(10);
  await expect.poll(column).toBe(360);
  await separator.focus();
  await page.keyboard.press("ArrowRight");
  await expect.poll(column).toBe(384);
  await drag(232 + 500);
  await expect.poll(column).toBe(500);
  await start(page);
  await expect.poll(column).toBe(500);
  // Never more than half.
  await page.setViewportSize({ width: 1200, height: 780 });
  await expect.poll(column).toBe((1200 - 232) / 2);
});

test("the two columns differ in their background", async ({ page }) => {
  for (const scheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await on(page);
    const colour = (column: ReturnType<typeof chatColumn>) => column.evaluate((el) => getComputedStyle(el.closest("[data-column]")!).backgroundColor);
    expect(await colour(chatColumn(page)), scheme).not.toBe("rgba(0, 0, 0, 0)");
    expect(await colour(chatColumn(page)), scheme).not.toBe(await page.evaluate(() => getComputedStyle(document.body).backgroundColor));
  }
});

test("with no room for both, one column and a switch", async ({ page }) => {
  await on(page, { width: 900, height: 600 });
  await expect(chatColumn(page)).toBeHidden();
  await expect(page.getByRole("separator")).toHaveCount(0);
  await expect(button(menu(page), "Hide chat")).toHaveCount(0);
  await thread(page, 1).click();
  await expect(chatColumn(page)).toBeVisible();
  await expect(main(page)).toBeHidden();
  await expect(button(switcher(page), "Chat")).toHaveAttribute("aria-pressed", "true");
  await message(page).fill("kept");
  await button(switcher(page), "Page").click();
  await expect(mainTitle(page)).toBeVisible();
  await expect(chatColumn(page)).toBeHidden();
  await button(switcher(page), "Chat").click();
  await expect(message(page)).toHaveValue("kept");
  // What the chat opens comes into view.
  await openBeside(page, 1, { kind: "budgets" });
  await expect(mainTitle(page)).toHaveText("Budgets");
  await expect(chatColumn(page)).toBeHidden();
});

test("finance pages at 360 px: nothing is cut off, and only the content scrolls", async ({ page }) => {
  await on(page, { width: 232 + 360, height: 600 });
  const pages = { Overview: { kind: "overview" }, Transactions: { kind: "transactions" }, Accounts: { kind: "accounts" }, Budgets: { kind: "budgets" }, Import: { kind: "import", tab: "todo" }, "Sort by shop": { kind: "categories", section: "shops" } };
  for (const [name, to] of Object.entries(pages)) {
    await go(page, to);
    await expect(mainTitle(page)).toHaveText(name);
    await expect(main(page).getByRole("status", { name: "Loading" })).toHaveCount(0);
    expect(await main(page).evaluate((el) => el.scrollWidth - el.clientWidth), name).toBe(0);
    await main(page).evaluate((el) => (el.scrollTop = el.scrollHeight));
    await expect(button(menu(page), "Settings")).toBeInViewport({ ratio: 1 });
  }
  // The chat too.
  await thread(page, 1).click();
  for (const it of [message(page), button(chatColumn(page), "Attach a file"), button(chatColumn(page), "Send")]) await expect(it).toBeInViewport({ ratio: 1 });
});

test("⌘F finds the search field of the page, also from the chat", async ({ page }) => {
  await on(page);
  await go(page, { kind: "transactions" });
  await expect(main(page).getByRole("searchbox")).toBeVisible();
  await message(page).focus();
  await page.keyboard.press("ControlOrMeta+f");
  await expect(main(page).getByRole("searchbox")).toBeFocused();
});

test("the finishing button of a page stays in the app column", async ({ page }) => {
  await on(page);
  await go(page, { kind: "import" });
  await choose(page, "everyday.csv");
  await expect(page.locator("#page-bar").getByRole("group", { name: "Next step" })).toBeVisible();
  await expect(bar(page)).toHaveCount(1);
});
