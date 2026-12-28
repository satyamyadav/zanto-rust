import { readFileSync } from "node:fs";
import { test, expect, type Page } from "@playwright/test";
import { WORDS } from "../../src/lib/toolwords";
import { button, go, start, title, toast } from "./finance";

const ON = { assistant: { on: true, provider: "ollama", model: "mock-small" } };
const box = (page: Page) => page.getByRole("textbox", { name: "Message" });
const main = (page: Page) => page.locator("main");
const menu = (page: Page) => page.getByRole("navigation", { name: "Main menu" });
const chats = (page: Page) => menu(page).getByRole("region", { name: /chats/i });
const question = (page: Page) => page.getByRole("form", { name: "Question from the assistant" });
const steps = (page: Page) => page.getByRole("group", { name: "Next steps" });
const running = (page: Page) => button(page, "Stop");

async function open(page: Page, set: object = {}) {
  await start(page, { __mockDelay: 0, __mockSettings: ON, ...set });
  await button(menu(page), "New chat").click();
}
async function send(page: Page, text: string) {
  await box(page).fill(text);
  await box(page).press("Enter");
}

test("every tool has plain words", () => {
  const names = ["../zanto-core/src/tools/mod.rs", "src-tauri/src/assistant.rs"].flatMap((file) =>
    [...readFileSync(file, "utf8").matchAll(/^\s*"([a-z]+(?:_[a-z]+)*)" =>/gm)].map((m) => m[1]),
  );
  expect(names.length).toBeGreaterThan(25);
  expect([...names, "ask", "open_page"].filter((n) => !WORDS[n])).toEqual([]);
});

test("a new chat: a suggestion sends its own text, and the answer has steps and a card", async ({ page }) => {
  await open(page);
  await button(page, "What can you do?").click();
  await expect(main(page).getByText("What can you do?", { exact: true }).last()).toBeVisible();
  await expect(main(page)).toContainText("You bought groceries.");
  await expect(main(page)).toContainText("Looked at");
  await expect(page.getByRole("figure", { name: "Groceries" })).toBeVisible();
  await expect(chats(page)).toContainText("What can you do?");
  await expect(page.getByText("On this Mac", { exact: true })).toBeVisible();
  await button(page, "Open Groceries beside the chat").click();
  await expect(page.getByRole("complementary")).toContainText("Transactions");
});

test("text from the model and from the user is never HTML", async ({ page }) => {
  await open(page);
  await send(page, "a <b>bold</b>\nsecond line");
  await expect(main(page).getByText("a <b>bold</b>\nsecond line").last()).toBeVisible();
  await page.evaluate(() => {
    const { commands } = (window as any).app;
    const real = commands.read_chat;
    commands.read_chat = (a: any) => {
      const read = real(a);
      const last = read.messages.at(-1);
      last.text = '<img src=x onerror="window.hit=1"> [link](javascript:window.hit=1) ![p](https://example.com/a.png) `/mock/Documents/a.pdf`';
      return read;
    };
  });
  await expect(running(page)).toHaveCount(0);
  await button(menu(page), "Budgets").click();
  await chats(page).getByRole("button", { name: /^a <b>/ }).first().click();
  await expect(main(page)).toContainText('<img src=x onerror="window.hit=1">');
  await expect(main(page).locator("img")).toHaveCount(0);
  await expect(main(page)).toContainText("Picture");
  await expect(button(main(page), "/mock/Documents/a.pdf")).toBeVisible();
  expect(await page.evaluate(() => (window as any).hit)).toBeUndefined();
});

test("writing while it answers waits; Stop pauses the list", async ({ page }) => {
  await open(page, { __mockDelay: 40 });
  await send(page, "a slow one");
  await expect(running(page)).toBeVisible();
  await send(page, "and then this");
  const waiting = page.getByRole("group", { name: "Waiting messages" });
  await expect(waiting).toContainText("and then this");
  await running(page).click();
  await expect(main(page)).toContainText("Stopped.");
  await expect(waiting).toContainText("1 message waiting.");
  await button(waiting, "Send now").click();
  await expect(waiting).toHaveCount(0);
  await expect(main(page).getByText("and then this", { exact: true })).toBeVisible();
});

test("a question takes the place of the ask box, and the typed text comes back", async ({ page }) => {
  await open(page, { __mockDelay: 60 });
  await send(page, "two questions");
  await box(page).fill("half a sentence");
  await expect(question(page)).toContainText("notes.txt");
  await expect(box(page)).toHaveCount(0);
  await page.keyboard.press("Enter");
  await expect(question(page)).toBeVisible();
  await button(question(page), "Once").click();
  await expect(question(page)).toContainText("example.com");
  await page.keyboard.press("Escape");
  await expect(box(page)).toHaveValue("half a sentence");
  await expect(main(page)).toContainText("Then I leave it.");
});

for (const [text, place] of [["a form", "box"], ["an inline form", "inline"]]) {
  test(`a form ${place}: a required field, then one line with the answers`, async ({ page }) => {
    await open(page);
    await send(page, text);
    await expect(question(page)).toBeVisible();
    await expect(box(page)).toHaveCount(place === "box" ? 0 : 1);
    await button(question(page), "Send").click();
    await expect(question(page)).toContainText('Fill in "Account".');
    await question(page).getByLabel("Account").selectOption("Everyday");
    await question(page).getByLabel("From").fill("2026-12-01");
    await button(question(page), "Send").click();
    await expect(question(page)).toHaveCount(0);
    await expect(main(page)).toContainText("You answered: Account: Everyday · From: 1 Dec 2026");
  });
}

test("next steps: zanto's send or open, the assistant's only fill the box", async ({ page }) => {
  await open(page);
  await send(page, "what next");
  await button(steps(page), "Compare with November").click();
  await expect(box(page)).toHaveValue("Compare with November");
  await expect(box(page)).toBeFocused();
  await button(steps(page), "Show these payments").click();
  await expect(page.getByRole("complementary")).toContainText("Transactions");
  await box(page).fill("");
  await button(steps(page), "Set a budget for Groceries").click();
  await expect(main(page).getByText("Set a budget for Groceries", { exact: true }).last()).toBeVisible();
  await expect(steps(page)).toHaveCount(0);
});

test("an error has its text and buttons, and stays after reopening", async ({ page }) => {
  await open(page);
  await send(page, "bad key");
  const error = main(page).getByRole("alert");
  await expect(error).toContainText("Ollama didn't accept your key.");
  await expect(button(error, "Change key")).toBeVisible();
  await button(menu(page), "Budgets").click();
  await chats(page).getByRole("button", { name: /^bad key/ }).click();
  await expect(error).toContainText("Ollama didn't accept your key.");
  await expect(chats(page).getByTitle("failed")).toBeVisible();
});

test("a yes after a refusal names the computer that gets the data", async ({ page }) => {
  const away = { address: "http://192.168.1.5:11434", window: null, keySaved: false, online: true, host: "192.168.1.5:11434" };
  await open(page, { __mockSettings: { ...ON, providers: { ollama: away } } });
  await send(page, "consent");
  await expect(main(page).getByRole("alert")).toContainText("it would be sent to Ollama on 192.168.1.5:11434.");
  await expect(button(main(page), "Allow for Ollama on 192.168.1.5:11434")).toBeVisible();
});

test("the list: rename, archive, delete at once, with Undo", async ({ page }) => {
  await open(page);
  await send(page, "first one");
  await expect(main(page)).toContainText("You bought groceries.");
  const options = () => chats(page).getByRole("button", { name: /^Options for/ });
  await options().click();
  await page.getByRole("menuitem", { name: "Rename" }).click();
  const field = chats(page).getByRole("textbox", { name: "New title" });
  await field.fill("Food");
  await field.press("Enter");
  await expect(title(page)).toHaveText("Food");
  await options().click();
  await page.getByRole("menuitem", { name: "Archive" }).click();
  await expect(chats(page)).toContainText("Your chats appear here.");
  await button(chats(page), "Archived").click();
  await expect(chats(page).getByRole("button", { name: "Food", exact: true })).toBeVisible();
  await chats(page).getByRole("button", { name: "Food", exact: true }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Delete" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(chats(page)).toContainText("No archived chats.");
  await button(toast(page), "Undo").click();
  await expect(chats(page).getByRole("button", { name: "Food", exact: true })).toBeVisible();
});

test("assistant off: a chat can be read, and the ask box is replaced", async ({ page }) => {
  await open(page);
  await send(page, "hello");
  await expect(main(page)).toContainText("You bought groceries.");
  await page.evaluate(() => ((window as any).app.assistant.on = false));
  await expect(box(page)).toHaveCount(0);
  await expect(button(page.getByRole("group", { name: "Your message" }), "Turn on the assistant")).toBeVisible();
  await expect(chats(page)).toBeVisible();
});

test("pasted long text becomes a chip and is sent with the message", async ({ page }) => {
  await open(page);
  await box(page).evaluate((el) => {
    const data = new DataTransfer();
    data.setData("text/plain", "x".repeat(3204));
    el.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  });
  await expect(button(main(page), "Pasted text, 3,204 characters")).toBeVisible();
  await expect(box(page)).toHaveValue("");
  await button(page, "Send").click();
  await expect(main(page).getByText("x".repeat(3204))).toBeVisible();
});

test("at 900 × 600 only the content scrolls", async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 600 });
  await open(page);
  await send(page, "a slow one");
  await expect(main(page)).toContainText("This is a long answer.");
  await expect(running(page)).toHaveCount(0, { timeout: 20_000 });
  for (const it of [box(page), button(menu(page), "Settings")]) await expect(it).toBeInViewport({ ratio: 1 });
  expect(await page.evaluate(() => document.documentElement.scrollHeight - innerHeight)).toBeLessThanOrEqual(0);
  await main(page).evaluate((el) => (el.scrollTop = 0));
  await button(page, "Jump to latest").click();
  await expect.poll(() => main(page).evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight)).toBeLessThan(40);
});

test("content that grows as a scroll event arrives doesn't stop the following", async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 600 });
  await open(page);
  await send(page, "a slow one");
  await expect(main(page)).toContainText("This is a long answer.");
  await expect(running(page)).toHaveCount(0, { timeout: 20_000 });
  const gap = () => main(page).evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight);
  await expect.poll(gap).toBeLessThan(40);
  // The event of an earlier scroll is handled after a card has made the answer longer.
  await main(page).evaluate((el) => {
    const card = document.createElement("div");
    card.style.height = "400px";
    el.querySelector(".space-y-5")!.append(card);
    el.dispatchEvent(new Event("scroll"));
  });
  await expect.poll(gap).toBeLessThan(40);
  await expect(button(page, "Jump to latest")).toBeHidden();
});
