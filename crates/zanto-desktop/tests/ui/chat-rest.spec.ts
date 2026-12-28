import { test, expect, type Page } from "@playwright/test";
import { button, chatColumn, start } from "./finance";

const ON = { assistant: { on: true, provider: "ollama", model: "mock-small" }, folders: ["/mock/Documents"] };
const box = (page: Page) => page.getByRole("textbox", { name: "Message" });
const files = (page: Page) => page.getByRole("listbox", { name: "Files" });
const beside = (page: Page) => page.locator("main");

async function open(page: Page, set: object = {}) {
  await start(page, { __mockDelay: 0, __mockSettings: { ...ON, ...set } });
  await button(page.getByRole("navigation", { name: "Main menu" }), "New chat").click();
}
async function send(page: Page, text: string) {
  await box(page).fill(text);
  await box(page).press("Enter");
}

test('"@" after a space lists files, and a chosen one goes into the text', async ({ page }) => {
  await open(page);
  await box(page).fill("read @not");
  await expect(files(page).getByRole("option")).toHaveText([/notes\.txt/]);
  await box(page).press("Enter");
  await expect(box(page)).toHaveValue("read /mock/Documents/notes.txt ");
  await expect(files(page)).toHaveCount(0);
});

test('"@" without a space or without a match opens nothing, and Enter sends', async ({ page }) => {
  await open(page);
  await box(page).fill("mail@not");
  await expect(files(page)).toHaveCount(0);
  await send(page, "see @john");
  await expect(chatColumn(page)).toContainText("You bought groceries.");
});

test("the model menu says how full the context is, only if switched on", async ({ page }) => {
  await open(page, { showContext: true });
  await send(page, "hello");
  await expect(chatColumn(page)).toContainText("You bought groceries.");
  await button(page, "mock-small · On this Mac").click();
  await expect(page.getByRole("menu")).toContainText("Context 43 % full");
});

test("a card marked for the side opens beside the chat", async ({ page }) => {
  await open(page);
  await send(page, "aside please");
  await expect(beside(page).getByRole("figure", { name: "Letter" })).toContainText("Dear landlord");
  await button(page, "Previous page").click();
  await expect(beside(page).getByRole("figure", { name: "Letter" })).toHaveCount(0);
  await button(page, "Open Letter beside the chat").click();
  await expect(beside(page).getByRole("figure", { name: "Letter" })).toBeVisible();
});

test('"+" offers to attach a file, and the skills', async ({ page }) => {
  await open(page);
  await button(page, "Attach a file").click();
  await expect(page.getByRole("menuitem", { name: "Attach a file…" })).toBeVisible();
  await page.getByRole("menuitem", { name: "Skill: Monthly report" }).click();
  await expect(button(page, "Remove the skill")).toBeVisible();
});
