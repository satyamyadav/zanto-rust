import { readFileSync } from "node:fs";
import { test, expect, type Page } from "@playwright/test";
import { declined, toolWords, WORDS } from "../../src/lib/toolwords";
import { button, chatColumn, go, start, title, toast } from "./finance";

const ON = { assistant: { on: true, provider: "ollama", model: "mock-small" } };
const box = (page: Page) => page.getByRole("textbox", { name: "Message" });
const menu = (page: Page) => page.getByRole("navigation", { name: "Main menu" });
const chats = (page: Page) => menu(page).getByRole("region", { name: /chats/i });
const question = (page: Page) => page.getByRole("form", { name: "Question from the assistant" });
const steps = (page: Page) => page.getByRole("group", { name: "Next steps" });
const running = (page: Page) => button(page, "Stop");

/** What scrolls in the chat column. */
const chatScroll = (page: Page) => chatColumn(page).locator("[data-area]");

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

test("a step that changes something claims it only once it is done", () => {
  const no = "The user said no. Nothing was changed.";
  const skip = "The user skipped the form. Nothing was changed. Don't ask again.";
  const step = (name: string, ok?: boolean, text = "") => toolWords({ name, args: {}, ok, text } as never);
  const changing = {
    add_transaction: ["Adding a payment", "Added a payment"],
    add_transfer: ["Adding a transfer", "Added a transfer"],
    change_transactions: ["Changing payments", "Changed payments"],
    delete_transactions: ["Deleting payments", "Deleted payments"],
    add_category: ["Adding a category", "Added a category"],
    add_rule: ["Adding a rule", "Added a rule"],
    save_account: ["Saving an account", "Saved an account"],
    set_budget: ["Setting a budget", "Set a budget"],
    set_goal: ["Setting a goal", "Set a goal"],
    answer_review: ["Answering a question about your payments", "Answered a question about your payments"],
    import_statement: ["Importing a file", "Imported a file"],
    undo_last: ["Undoing a change", "Undid a change"],
    write_file: ["Writing a file", "Wrote a file"],
    edit_file: ["Changing a file", "Changed a file"],
    run_command: ["Running a command", "Ran a command"],
    save_document: ["Saving to the Library", "Saved to the Library"],
  };
  for (const [name, [doing, done]] of Object.entries(changing)) {
    expect([step(name), step(name, true)]).toEqual([doing, done]);
    // What went wrong reads as before.
    expect(step(name, false, "There is no account with id 9.")).toBe(done);
  }
  const skipped = "Skipped: adding a payment";
  for (const text of [no, skip, "stopped by the user", "Stopped by the user. Nothing was changed."]) {
    expect(step("add_transaction", false, text)).toBe(skipped);
    expect(declined({ name: "add_transaction", ok: false, text })).toBe(true);
  }
  for (const name of ["write_file", "edit_file", "run_command"]) {
    expect(declined({ name, ok: false, text: "the user didn't allow it" })).toBe(true);
  }
  // This text of a tool of Finance can stand for a change that was saved.
  expect(declined({ name: "add_transaction", ok: false, text: "the user didn't allow it" })).toBe(false);
  expect(declined({ name: "add_transaction", ok: true, text: no })).toBe(false);
  expect(declined({ name: "read_file", ok: false, text: no })).toBe(false);
});

test("a change that the user refuses isn't shown as done or as failed, also in an old chat", async ({ page }) => {
  await open(page);
  await send(page, "delete them");
  await expect(question(page)).toBeVisible();
  const column = chatColumn(page);
  await expect(column.locator("summary").filter({ hasText: "Deleting payments…" })).toBeVisible();
  await expect(column).not.toContainText("Deleted payments");
  await button(question(page), "Keep").click();
  const line = column.locator("summary").filter({ hasText: "Skipped: deleting payments" });
  await expect(line).toHaveText("Skipped: deleting payments");
  await line.click();
  await expect(column).not.toContainText("didn't work");
  // Read again from what is stored.
  await button(menu(page), "New chat").click();
  await button(chats(page), "delete them").click();
  await expect(column.locator("summary").filter({ hasText: "Skipped: deleting payments" })).toHaveText("Skipped: deleting payments");
  await expect(column).not.toContainText("didn't work");
});

test("a long yes/no card opens at its question, with the safe answer in focus", async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 600 });
  await open(page);
  await send(page, "a long list");
  const card = question(page);
  const no = button(card, "Keep");
  await expect(no).toBeFocused();
  await expect(no).toBeInViewport({ ratio: 1 });
  await expect(button(card, "Delete")).toBeInViewport({ ratio: 1 });
  const text = card.getByText("Delete 40 payments?");
  // The first line is at the top of what shows, and nothing around it has scrolled away.
  expect(await text.evaluate((el) => {
    const around = el.closest("form")!.parentElement!;
    return [el.scrollTop, around.scrollTop, el.getBoundingClientRect().top >= around.getBoundingClientRect().top];
  })).toEqual([0, 0, true]);
  await expect(no).toHaveAccessibleDescription(/^Delete 40 payments\?/);
  // The keys reach the rest of the question, and Enter answers no.
  await page.keyboard.press("End");
  await expect.poll(() => text.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
  await page.keyboard.press("Home");
  await expect.poll(() => text.evaluate((el) => el.scrollTop)).toBe(0);
  await expect(no).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(chatColumn(page)).toContainText("Then I leave it.");
});

for (const missing of [false, true]) {
  test(`Open Ollama opens the app${missing ? ", or says that it opened the website" : ""}`, async ({ page }) => {
    await open(page, { __mockNoOllamaApp: missing });
    await send(page, "not running");
    const said = chatColumn(page).getByText("zanto couldn't open an Ollama app on this Mac, so it opened ollama.com.");
    await button(chatColumn(page), "Open Ollama").click();
    await expect(said).toHaveCount(missing ? 1 : 0);
  });
}

test("a new chat: a suggestion sends its own text, and the answer has steps and a card", async ({ page }) => {
  await open(page);
  await button(page, "What can you do?").click();
  await expect(chatColumn(page).getByText("What can you do?", { exact: true }).last()).toBeVisible();
  await expect(chatColumn(page)).toContainText("You bought groceries.");
  await expect(chatColumn(page)).toContainText("Looked at");
  await expect(page.getByRole("figure", { name: "Groceries" })).toBeVisible();
  await expect(chats(page)).toContainText("What can you do?");
  await expect(button(chatColumn(page), /On this Mac/)).toBeVisible();
  // At the end of the answer the view follows it down: a click before that can miss what moves.
  await expect(running(page)).toHaveCount(0);
  await expect(button(chatColumn(page), "Try again")).toBeAttached();
  await button(page, "Open Groceries beside the chat").click();
  await expect(title(page)).toHaveText("Transactions");
});

test("text from the model and from the user is never HTML", async ({ page }) => {
  await open(page);
  await send(page, "a <b>bold</b>\nsecond line");
  await expect(chatColumn(page).getByText("a <b>bold</b>\nsecond line").last()).toBeVisible();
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
  await expect(chatColumn(page)).toContainText('<img src=x onerror="window.hit=1">');
  await expect(chatColumn(page).locator("img")).toHaveCount(0);
  await expect(chatColumn(page)).toContainText("Picture");
  await expect(button(chatColumn(page), "/mock/Documents/a.pdf")).toBeVisible();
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
  await expect(chatColumn(page)).toContainText("Stopped.");
  await expect(waiting).toContainText("1 message waiting.");
  await button(waiting, "Send now").click();
  await expect(waiting).toHaveCount(0);
  await expect(chatColumn(page).getByText("and then this", { exact: true })).toBeVisible();
});

test("a question opens above the ask box, which keeps the typed text and takes a message", async ({ page }) => {
  await open(page, { __mockDelay: 60 });
  await send(page, "two questions");
  await box(page).fill("half a sentence");
  await expect(question(page)).toContainText("notes.txt");
  // The end stays in view.
  await expect.poll(() => chatScroll(page).evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight)).toBeLessThan(40);
  await expect(button(page, "Jump to latest")).toHaveCount(0);
  // The cursor stays: Enter here doesn't answer.
  await expect(box(page)).toBeFocused();
  await expect(box(page)).toHaveValue("half a sentence");
  const above = (await question(page).boundingBox())!;
  expect(above.y + above.height).toBeLessThanOrEqual((await box(page).boundingBox())!.y);
  await box(page).press("Enter");
  await expect(question(page)).toBeVisible();
  await expect(page.getByRole("group", { name: "Waiting messages" })).toContainText("half a sentence");
  await box(page).fill("and more");
  await button(question(page), "Once").click();
  await expect(question(page)).toContainText("example.com");
  await button(question(page), "No").focus();
  await page.keyboard.press("Escape");
  await expect(question(page)).toHaveCount(0);
  await expect(chatColumn(page)).toContainText("Then I leave it.");
  await expect(box(page)).toHaveValue("and more");
});

for (const [text, place] of [["a form", "above the box"], ["an inline form", "in the answer"]]) {
  test(`a form ${place}: a required field, then one line with the answers`, async ({ page }) => {
    await open(page);
    await send(page, text);
    await expect(question(page)).toBeVisible();
    await expect(box(page)).toHaveCount(1);
    await box(page).fill("kept");
    await button(question(page), "Send").click();
    await expect(question(page)).toContainText('Fill in "Account".');
    await question(page).getByLabel("Account").selectOption("Everyday");
    await question(page).getByLabel("From").fill("2026-12-01");
    await button(question(page), "Send").click();
    await expect(question(page)).toHaveCount(0);
    await expect(chatColumn(page)).toContainText("You answered: Account: Everyday · From: 1 Dec 2026");
    await expect(box(page)).toHaveValue("kept");
  });
}

test("a form starts with its values, keeps what was typed and sends numbers as typed", async ({ page }) => {
  await open(page);
  await send(page, "a form");
  const most = question(page).getByLabel("At most");
  await expect(most).toHaveValue("25");
  await most.fill("1,000.50");
  await button(menu(page), "Budgets").click();
  await chats(page).getByRole("button", { name: /^a form/ }).first().click();
  await expect(most).toHaveValue("1,000.50");
  await question(page).getByLabel("Account").selectOption("Savings");
  await question(page).getByLabel("From").fill("2026-12-01");
  await button(question(page), "Send").click();
  await expect(chatColumn(page)).toContainText("At most: 1,000.50");
});

test("next steps: zanto's send or open, the assistant's only fill the box", async ({ page }) => {
  await open(page);
  await send(page, "what next");
  await button(steps(page), "Compare with November").click();
  await expect(box(page)).toHaveValue("Compare with November");
  await expect(box(page)).toBeFocused();
  await button(steps(page), "Show these payments").click();
  await expect(title(page)).toHaveText("Transactions");
  await box(page).fill("");
  await button(steps(page), "Set a budget for Groceries").click();
  await expect(chatColumn(page).getByText("Set a budget for Groceries", { exact: true }).last()).toBeVisible();
  await expect(steps(page)).toHaveCount(0);
});

test("an error has its text and buttons, and stays after reopening", async ({ page }) => {
  await open(page);
  await send(page, "bad key");
  const error = chatColumn(page).getByRole("alert");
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
  await expect(chatColumn(page).getByRole("alert")).toContainText("it would be sent to Ollama on 192.168.1.5:11434.");
  await expect(button(chatColumn(page), "Allow for Ollama on 192.168.1.5:11434")).toBeVisible();
});

test("the list: rename, archive, delete at once, with Undo", async ({ page }) => {
  await open(page);
  await send(page, "first one");
  await expect(chatColumn(page)).toContainText("You bought groceries.");
  const options = () => chats(page).getByRole("button", { name: /^Options for/ });
  await options().click();
  await page.getByRole("menuitem", { name: "Rename" }).click();
  const field = chats(page).getByRole("textbox", { name: "New title" });
  await field.fill("Food");
  await field.press("Enter");
  await expect(chatColumn(page).getByRole("heading", { level: 2 }).first()).toHaveText("Food");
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

test("a choice from a chat's menu leaves nothing behind that closes the next one", async ({ page }) => {
  await open(page);
  await send(page, "first one");
  await expect(chatColumn(page)).toContainText("You bought groceries.");
  // As on a busy computer: what the menu sets up 1 ms after it opened comes only after the choice.
  await page.evaluate(() => {
    const real = window.setTimeout.bind(window);
    window.setTimeout = ((run: () => void, ms?: number) => real(run, ms === 1 ? 300 : ms)) as typeof setTimeout;
  });
  // Waits its turn behind those, then counts the menus that still listen for a click elsewhere.
  const listening = () =>
    page.evaluate(async () => {
      await new Promise((r) => setTimeout(r, 1));
      return (globalThis as any).bitsDismissableLayers.size as number;
    });
  const choose = async (item: string) => {
    await chats(page).getByRole("button", { name: /^Options for/ }).click();
    await page.getByRole("menuitem", { name: item }).click();
  };
  const field = chats(page).getByRole("textbox", { name: "New title" });
  await choose("Rename");
  await expect(field).toBeFocused();
  expect(await listening()).toBe(0);
  await field.press("Escape");
  await choose("Archive");
  await expect(chats(page)).toContainText("Your chats appear here.");
  expect(await listening()).toBe(0);
  await button(chats(page), "Archived").click();
  await choose("Delete");
  await expect(chats(page)).toContainText("No archived chats.");
  expect(await listening()).toBe(0);
});

test("assistant off: a chat can be read, and the ask box is replaced", async ({ page }) => {
  await open(page);
  await send(page, "hello");
  await expect(chatColumn(page)).toContainText("You bought groceries.");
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
  await expect(button(chatColumn(page), "Pasted text, 3,204 characters")).toBeVisible();
  await expect(box(page)).toHaveValue("");
  await button(page, "Send").click();
  await expect(chatColumn(page).getByText("x".repeat(3204))).toBeVisible();
});

test("at 900 × 600 only the content scrolls", async ({ page }) => {
  // The long answer comes word by word, each after 30 ms: at least 15 s, and more on a busy computer.
  test.slow();
  await page.setViewportSize({ width: 900, height: 600 });
  await open(page);
  await send(page, "a slow one");
  await expect(chatColumn(page)).toContainText("This is a long answer.");
  await expect(running(page)).toHaveCount(0, { timeout: 60_000 });
  for (const it of [box(page), button(menu(page), "Settings")]) await expect(it).toBeInViewport({ ratio: 1 });
  expect(await page.evaluate(() => document.documentElement.scrollHeight - innerHeight)).toBeLessThanOrEqual(0);
  await chatScroll(page).evaluate((el) => (el.scrollTop = 0));
  await button(page, "Jump to latest").click();
  await expect.poll(() => chatScroll(page).evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight)).toBeLessThan(40);
});

test("content that grows as a scroll event arrives doesn't stop the following", async ({ page }) => {
  // The long answer comes word by word, each after 30 ms: at least 15 s, and more on a busy computer.
  test.slow();
  await page.setViewportSize({ width: 900, height: 600 });
  await open(page);
  await send(page, "a slow one");
  await expect(chatColumn(page)).toContainText("This is a long answer.");
  await expect(running(page)).toHaveCount(0, { timeout: 60_000 });
  const gap = () => chatScroll(page).evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight);
  await expect.poll(gap).toBeLessThan(40);
  // The event of an earlier scroll is handled after a card has made the answer longer.
  await chatScroll(page).evaluate((el) => {
    const card = document.createElement("div");
    card.style.height = "400px";
    el.querySelector(".space-y-4")!.append(card);
    el.dispatchEvent(new Event("scroll"));
  });
  await expect.poll(gap).toBeLessThan(40);
  await expect(button(page, "Jump to latest")).toBeHidden();
});

test("a new chat keeps the ask box at the bottom, with the suggestions above it", async ({ page }) => {
  await open(page);
  const box = (await chatColumn(page).getByRole("textbox").boundingBox())!;
  const step = (await button(page, "What can you do?").boundingBox())!;
  expect(step.y + step.height).toBeLessThan(box.y);
  expect(page.viewportSize()!.height - box.y).toBeLessThan(200);
});
