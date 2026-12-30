import { test, expect, type Locator, type Page } from "@playwright/test";
import { load } from "./app";

const SHOTS = process.env.SHOTS;
const button = (page: Page | Locator, name: string | RegExp) => page.getByRole("button", { name, exact: typeof name === "string" });
const menu = (page: Page) => page.getByRole("navigation", { name: "Main menu" });
const main = (page: Page) => page.locator("main");
const shot = async (page: Page, name: string) => SHOTS && (await page.screenshot({ path: `${SHOTS}/${name}.png` }));
const settings = (page: Page) =>
  page.evaluate(async () => (await import(/* @vite-ignore */ "/src/lib/ipc.ts" as string)).ipc.getSettings());

test.use({ viewport: { width: 900, height: 600 } });

async function setup(page: Page, given: object = {}) {
  await page.addInitScript((g) => Object.assign(window, g), given);
  await page.goto("/");
  await button(menu(page), "Turn on the assistant").click();
}

test("on this Mac: not running, no model, download with cancel, test, done", async ({ page }) => {
  await setup(page, { __mockModels: "off" });
  await shot(page, "where");
  await button(page, /^On this Mac/).click();
  await expect(main(page)).toContainText("Ollama isn't installed, or it isn't open.");
  await page.evaluate(() => Object.assign(window, { __mockModels: [] }));
  // It goes on by itself.
  await expect(main(page)).toContainText("It has no model yet.", { timeout: 8000 });
  await page.evaluate(() => Object.assign(window, { __mockPullHeld: true }));
  await button(page, "Download (6.6 GB)").click();
  await button(page, "Cancel").click();
  await expect(button(page, "Download (6.6 GB)")).toBeVisible();
  await expect(main(page).getByRole("alert")).toHaveCount(0);
  await button(page, "Download (6.6 GB)").click();
  await expect(page.getByRole("progressbar")).toBeVisible();
  await page.evaluate(() => Object.assign(window, { __mockPullHeld: false }));
  await button(page, "Use qwen3.5:9b").click();
  await expect(main(page)).toContainText("Can use tools: yes");
  expect((await settings(page)).assistant.on, "nothing is saved before Done").toBe(false);
  await shot(page, "test");
  await button(page, "Done").click();
  expect((await settings(page)).assistant).toEqual({ on: true, provider: "ollama", model: "qwen3.5:9b" });
  await expect(button(menu(page), "New chat")).toBeVisible();
});

test("a cancelled download that answers late leaves the next one alone", async ({ page }) => {
  await setup(page, { __mockModels: [] });
  await button(page, /^On this Mac/).click();
  await load(page);
  await page.evaluate(() => {
    const w = window as any;
    w.ends = [];
    w.app.commands.pull_model = () => new Promise((_, end) => w.ends.push(end));
  });
  await button(page, "Download (6.6 GB)").click();
  await button(page, "Cancel").click();
  await button(page, "Download (6.6 GB)").click();
  await page.evaluate(async () => {
    (window as any).ends[0]("The download was stopped.");
    await new Promise((r) => setTimeout(r));
  });
  await expect(page.getByRole("progressbar")).toBeVisible();
  await expect(main(page).getByRole("alert")).toHaveCount(0);
});

test("online: a wrong key, then the right one; the key is saved only at Done", async ({ page }) => {
  await setup(page);
  await button(page, /^Online/).click();
  const key = page.getByLabel("Key", { exact: true });
  await expect(key).toHaveAttribute("type", "password");
  await key.fill("wrong");
  await button(page, "Continue").click();
  await expect(main(page).getByRole("alert")).toHaveText("OpenAI didn't accept your key.");
  await key.fill("test-key");
  await button(page, "Continue").click();
  await shot(page, "online");
  await button(page, "Use mock-online").click();
  await expect(main(page)).toContainText("Answers: yes");
  expect((await settings(page)).providers.openai.keySaved).toBe(false);
  await button(page, "Done").click();
  const now = await settings(page);
  expect(now.assistant).toEqual({ on: true, provider: "openai", model: "mock-online" });
  expect(now.providers.openai.keySaved).toBe(true);
  expect(await page.content()).not.toContain("test-key");
});

const on = { __mockSettings: { assistant: { on: true, provider: "ollama", model: "mock-small" }, financeConsent: ["openai"], folders: ["/mock/Documents"] } };
async function open(page: Page, section: string, given: object = on) {
  await page.addInitScript((g) => Object.assign(window, g), given);
  await page.goto("/");
  await button(menu(page), /^Settings/).click();
  await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: section }).click();
}

test("the assistant can be turned off and on, and finance data no longer sent", async ({ page }) => {
  await open(page, "Assistant");
  await shot(page, "assistant");
  const toggle = page.getByRole("switch", { name: "Assistant", exact: true });
  await toggle.click();
  await expect(button(menu(page), "Turn on the assistant")).toBeVisible();
  await toggle.click();
  await expect(button(menu(page), "New chat")).toBeVisible();
  await button(page, "Stop sending finance data to OpenAI").click();
  await expect(main(page)).toContainText("No online service may see your finance data.");
  await button(page, "Add the Anthropic key").click();
  await page.getByLabel("Anthropic key", { exact: true }).fill("test-key");
  await button(page, "Save").click();
  await expect(main(page)).toContainText("Saved in your Mac's keychain.");
  expect(await page.content()).not.toContain("test-key");
});

test("folders are listed and can be removed", async ({ page }) => {
  await open(page, "Files and web");
  await button(page, "Remove /mock/Documents").click();
  await expect(main(page)).toContainText("The assistant can only see files you attach.");
});

test("commands are off, and are switched on only after the warning", async ({ page }) => {
  await open(page, "Advanced");
  await page.getByText("For experts.").click();
  await shot(page, "advanced");
  const toggle = page.getByRole("switch", { name: "Commands" });
  await expect(toggle).not.toBeChecked();
  await toggle.click();
  await expect(page.getByRole("dialog")).toContainText("delete any file");
  await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click();
  await expect(toggle).not.toBeChecked();
  await toggle.click();
  await button(page.getByRole("dialog"), "Allow commands").click();
  await expect(toggle).toBeChecked();
});

test("skills: new, write, rename, delete and undo", async ({ page }) => {
  await open(page, "Advanced");
  await page.getByText("For experts.").click();
  await button(page, "Open skills").click();
  await button(page, "New").click();
  const name = page.getByRole("textbox", { name: "Name" });
  await name.fill("Tax list");
  await name.press("Tab");
  await page.getByRole("textbox", { name: "Text" }).fill("List what counts for tax.");
  await expect(main(page)).toContainText("Saved");
  await shot(page, "skills");
  const list = page.getByRole("list", { name: "Skills" });
  await expect(list).toContainText("Tax list");
  await button(page, "Delete").click();
  await expect(list).not.toContainText("Tax list");
  await button(page, "Undo").click();
  await expect(list).toContainText("Tax list");
});

test("another server on this Mac: address, key, list, test, done", async ({ page }) => {
  await setup(page);
  await button(page, /^On this Mac/).click();
  await button(page, "Another server").click();
  const address = page.getByLabel("Address");
  await address.fill("http://models.example.com");
  await button(page, "Continue").click();
  await expect(main(page).getByRole("alert")).toContainText("Use https://");
  await address.fill("http://localhost:1234");
  await page.getByLabel("Key, if the server wants one").fill("test-key");
  await button(page, "Continue").click();
  await expect(main(page)).not.toContainText("counts as online");
  await button(page, "Use mock-blind").click();
  await expect(main(page)).toContainText("This model can chat, but can't use your finance data.");
  await button(page, "Back").click();
  await expect(main(page)).toContainText("can't see your finances");
  await button(page, "Use mock-local").click();
  await expect(main(page)).toContainText("Can use tools: yes");
  expect((await settings(page)).providers.server.address, "nothing is saved before Done").toBeNull();
  await button(page, "Done").click();
  await expect(button(menu(page), "New chat")).toBeVisible();
  const now = await settings(page);
  expect(now.assistant).toEqual({ on: true, provider: "server", model: "mock-local" });
  expect(now.providers.server).toMatchObject({ address: "http://localhost:1234", keySaved: true, online: false });
  expect(await page.content()).not.toContain("test-key");
});

test("another server elsewhere is called online, by its host", async ({ page }) => {
  await setup(page);
  await button(page, /^On this Mac/).click();
  await button(page, "Another server").click();
  await page.getByLabel("Address").fill("https://localhost.evil.com/v1");
  await button(page, "Continue").click();
  await expect(main(page)).toContainText("localhost.evil.com is not this Mac, so it counts as online.");
});
