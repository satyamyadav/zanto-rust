import { test, expect, type Page } from "@playwright/test";
import { bar, button, choose, go, start } from "./finance";

const menu = (page: Page) => page.getByRole("navigation", { name: "Main menu" });
const main = (page: Page) => page.locator("main");
const side = (page: Page) => page.getByRole("complementary");
const mainTitle = (page: Page) => main(page).getByRole("heading", { level: 1 });
const sideTitle = (page: Page) => side(page).getByRole("heading", { level: 1 });
const message = (page: Page) => page.getByRole("textbox", { name: "Message" });
/** The ids of the chats in the list, from the top. */
let ids: string[] = [];
const chat = (n: number | null) => ({ kind: "chat", chatId: n && ids[n - 1] });
const thread = (page: Page, n: number) => menu(page).getByRole("region", { name: "Chats" }).getByRole("listitem").nth(n - 1).getByRole("button").first();
const openSide = (page: Page, n: number | null, to: object) =>
  page.evaluate(([id, to]) => (window as any).app.nav.openSide(id, to), [chat(n).chatId, to] as const);

/** With the assistant on, as after its setup, and 24 chats. */
async function on(page: Page, size = { width: 1200, height: 780 }) {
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
  await expect(menu(page).getByTitle("answering")).toHaveCount(0, { timeout: 25_000 });
}
const width = (page: Page) => side(page).evaluate((el) => el.getBoundingClientRect().width);

test("the menu with the assistant on: its order, and only the chats scroll", async ({ page }) => {
  await on(page, { width: 900, height: 600 });
  const names = await menu(page).getByRole("button").allInnerTexts();
  expect(names.slice(1, 8).map((n) => n.split("\n")[0])).toEqual(["New chat", "Overview", "Transactions", "Accounts", "Budgets", "Import", "Library"]);
  expect(names.at(-1)).toBe("Settings");
  await expect(menu(page)).not.toContainText("Turn on the assistant");
  await thread(page, 24).scrollIntoViewIfNeeded();
  for (const name of ["New chat", "Library", "Settings"]) await expect(button(menu(page), name)).toBeInViewport({ ratio: 1 });
  expect(await menu(page).evaluate((el) => el.scrollHeight - el.clientHeight)).toBe(0);
  await thread(page, 24).click();
  await expect(mainTitle(page)).toHaveText(await thread(page, 24).innerText());
  await expect(thread(page, 24)).toHaveAttribute("aria-current", "page");
  for (const name of ["New chat", "Library"]) {
    await button(menu(page), name).click();
    await expect(mainTitle(page)).toHaveText(name);
    await expect(menu(page).locator("[aria-current]")).toHaveCount(1);
  }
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
  // What was saved from chats stays within reach.
  await page.evaluate(() => ((window as any).app.assistant.saved = 1));
  await expect(button(menu(page), "Library")).toBeVisible();
});

test("a message being written stays with its chat", async ({ page }) => {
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
  await button(menu(page), "Budgets").click();
  await expect(mainTitle(page)).toHaveText("Budgets");
  await thread(page, 1).click();
  await expect(message(page)).toHaveValue("for the first");
  await button(menu(page), "New chat").click();
  await expect(message(page)).toHaveValue("for a new chat");
});

test("side panel: opens, replaces, goes back, closes, and belongs to its chat", async ({ page }) => {
  await on(page);
  await go(page, chat(1));
  await openSide(page, 1, { kind: "budgets" });
  await expect(sideTitle(page)).toHaveText("Budgets");
  await expect(side(page)).toHaveAccessibleName("Budgets");
  await expect(main(page)).toHaveAccessibleName(await mainTitle(page).innerText());
  expect(await page.evaluate(() => [...document.querySelectorAll("[id]")].map((e) => e.id).filter((id, i, all) => all.indexOf(id) !== i))).toEqual([]);
  await openSide(page, 1, { kind: "accounts" });
  await expect(sideTitle(page)).toHaveText("Accounts");
  await button(side(page), "Previous page").click();
  await expect(sideTitle(page)).toHaveText("Budgets");
  await expect(button(side(page), "Previous page")).toHaveCount(0);
  // Another chat has none; one that isn't open keeps the page for later.
  await openSide(page, 3, { kind: "import" });
  await expect(sideTitle(page)).toHaveText("Budgets");
  await thread(page, 2).click();
  await expect(side(page)).toHaveCount(0);
  await thread(page, 3).click();
  await expect(sideTitle(page)).toHaveText("Import");
  // Any other page closes it, and it comes back with its chat.
  await button(menu(page), "Accounts").click();
  await expect(side(page)).toHaveCount(0);
  await thread(page, 1).click();
  await expect(sideTitle(page)).toHaveText("Budgets");
  await button(side(page), "Close the side panel").click();
  await expect(side(page)).toHaveCount(0);
  await expect(message(page)).toBeFocused();
  await thread(page, 3).click();
  await sideTitle(page).focus();
  await page.keyboard.press("Escape");
  await expect(side(page)).toHaveCount(0);
});

test("a link in the side panel opens there, one to Settings and “Open as page” in the main area", async ({ page }) => {
  await on(page);
  await go(page, chat(1));
  await openSide(page, 1, { kind: "overview" });
  const talk = await mainTitle(page).innerText();
  await side(page).getByRole("button", { name: "Show", exact: true }).first().click();
  await page.getByRole("dialog").getByRole("button", { name: "Decide" }).click();
  await expect(sideTitle(page)).toHaveText("Import");
  await expect(mainTitle(page)).toHaveText(talk);
  await expect(sideTitle(page)).toBeFocused();
  // Filters too.
  await openSide(page, 1, { kind: "transactions" });
  await side(page).getByRole("searchbox").fill("dental");
  await expect(side(page).getByText("1 payment", { exact: true })).toBeVisible();
  await expect(mainTitle(page)).toHaveText(talk);
  await button(side(page), "Open as page").click();
  await expect(mainTitle(page)).toHaveText("Transactions");
  await expect(main(page).getByRole("searchbox")).toHaveValue("dental");
  await expect(side(page)).toHaveCount(0);

  await go(page, chat(1));
  await expect(sideTitle(page)).toHaveText("Transactions");
  await page.evaluate(() => (window as any).app.nav.side.go({ kind: "settings", section: "money" }));
  await expect(mainTitle(page)).toHaveText("Settings");
});

test("the panel keeps its scroll position, and doesn't take the focus from who is writing", async ({ page }) => {
  await on(page);
  await go(page, chat(1));
  await message(page).fill("half a sen");
  await openSide(page, 1, { kind: "overview" });
  await expect(side(page).getByRole("heading", { level: 2 }).first()).toBeVisible();
  await expect(message(page)).toBeFocused();
  const area = side(page).locator("[data-area]");
  await area.evaluate((el) => (el.scrollTop = 400));
  await thread(page, 2).click();
  await thread(page, 1).click();
  await expect.poll(() => area.evaluate((el) => el.scrollTop)).toBe(400);
  await expect(message(page)).toHaveValue("half a sen");
});

test("a new chat keeps its side panel when it gets its id", async ({ page }) => {
  await on(page);
  await go(page, chat(null));
  await openSide(page, null, { kind: "budgets" });
  await expect(sideTitle(page)).toHaveText("Budgets");
  await page.evaluate(() => (window as any).app.nav.replace({ kind: "chat", chatId: "chat-5" }));
  await expect(sideTitle(page)).toHaveText("Budgets");
  await button(menu(page), "New chat").click();
  await expect(side(page)).toHaveCount(0);
});

test("the width: 45 % at first, by mouse and keys from 360 px to 65 %, and remembered", async ({ page }) => {
  await on(page, { width: 1700, height: 780 });
  await go(page, chat(1));
  await openSide(page, 1, { kind: "budgets" });
  const room = 1700 - 232;
  await expect.poll(() => width(page)).toBe(Math.round(room * 0.45));
  const drag = async (to: number) => {
    const { x } = (await side(page).boundingBox())!;
    await page.mouse.move(x, 300);
    await page.mouse.down();
    await page.mouse.move(to, 320, { steps: 4 });
    await page.mouse.up();
  };
  await drag(300);
  await expect.poll(() => width(page)).toBe(Math.round(room * 0.65));
  await drag(1690);
  await expect.poll(() => width(page)).toBe(360);
  await page.getByRole("separator").focus();
  await page.keyboard.press("ArrowLeft");
  await expect.poll(() => width(page)).toBe(384);
  await drag(1700 - 700);
  await expect.poll(() => width(page)).toBe(700);
  await start(page);
  await go(page, chat(1));
  await openSide(page, 1, { kind: "budgets" });
  await expect.poll(() => width(page)).toBe(700);
  // The chat keeps its 480 px.
  await drag(300);
  await page.setViewportSize({ width: 1200, height: 780 });
  await expect.poll(() => main(page).evaluate((el) => el.clientWidth)).toBe(480);
});

test("in a small window the panel covers the chat, with a way back", async ({ page }) => {
  await on(page, { width: 900, height: 600 });
  await go(page, chat(1));
  await openSide(page, 1, { kind: "budgets" });
  await expect.poll(() => width(page)).toBe(900 - 232);
  await expect(page.getByRole("separator")).toHaveCount(0);
  await expect(page.locator("[inert] main")).toHaveCount(1);
  await button(side(page), "Back to chat").click();
  await expect(side(page)).toHaveCount(0);
  await expect(message(page)).toBeFocused();
});

test("finance pages in a panel of 360 px: nothing is cut off, and only the content scrolls", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("zanto-side-width", "0.1"));
  await on(page, { width: 1200, height: 600 });
  await go(page, chat(1));
  const pages = { Overview: { kind: "overview" }, Transactions: { kind: "transactions" }, Accounts: { kind: "accounts" }, Budgets: { kind: "budgets" }, Import: { kind: "import", tab: "todo" }, "Sort by shop": { kind: "categories", section: "shops" } };
  for (const [name, to] of Object.entries(pages)) {
    await openSide(page, 1, to);
    await expect(sideTitle(page)).toHaveText(name);
    await expect(side(page).getByRole("status", { name: "Loading" })).toHaveCount(0);
    expect(await width(page)).toBe(360);
    const area = side(page).locator("[data-area]");
    expect(await area.evaluate((el) => el.scrollWidth - el.clientWidth), name).toBe(0);
    await area.evaluate((el) => (el.scrollTop = el.scrollHeight));
    for (const it of [button(side(page), "Open as page"), message(page), button(menu(page), "Settings")]) await expect(it).toBeInViewport({ ratio: 1 });
  }
});

test("⌘F finds the search field of the panel", async ({ page }) => {
  await on(page);
  await go(page, chat(1));
  await openSide(page, 1, { kind: "transactions" });
  await expect(side(page).getByRole("searchbox")).toBeVisible();
  await page.keyboard.press("ControlOrMeta+f");
  await expect(side(page).getByRole("searchbox")).toBeFocused();
});

test("lists and the finishing button of a page work in the panel", async ({ page }) => {
  await on(page);
  await go(page, chat(1));
  await openSide(page, 1, { kind: "import", tab: "todo", group: "pairs" });
  const pairs = side(page).getByRole("group").filter({ has: page.getByRole("button", { name: /both|no\b|different/i }) });
  await expect(pairs).toHaveCount(2);
  await pairs.first().getByRole("button").last().click();
  await expect(pairs).toHaveCount(1);
  // The answered row is gone: the focus stays in the panel.
  await expect(page.locator("aside :focus")).toHaveCount(1);
  await openSide(page, 1, { kind: "import" });
  await choose(page, "everyday.csv");
  await expect(side(page).locator("#side-bar").getByRole("group", { name: "Next step" })).toBeVisible();
  await expect(bar(page)).toHaveCount(1);
});
