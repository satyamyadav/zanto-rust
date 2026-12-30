import { test, expect, type Page } from "@playwright/test";
import { closed, run } from "./app";

/** `load` runs in the page and gives the data for `live()`. */
async function open(page: Page, load = "async () => 'one'") {
  // Only the parts: the app would bring a second toast and dialog.
  await page.route("/parts", (r) => r.fulfill({ contentType: "text/html", body: "<!doctype html><body></body>" }));
  await page.goto("/parts");
  await page.evaluate((load) => ((window as any).load = (0, eval)(load)), load);
  await run(page, `import { show } from "/tests/ui/parts/show.ts"; window.app = show();`);
}
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });

test("typed text survives leaving the form, and Discard asks first", async ({ page }) => {
  await open(page);
  await button(page, "Edit").click();
  const name = page.getByLabel("Name");
  await name.fill("Every");
  // The page goes away under the form.
  await page.evaluate(() => (document.querySelectorAll("main button")[1] as HTMLElement).click());
  await expect(name).toHaveCount(0);
  await button(page, "Edit").click();
  await expect(name).toHaveValue("Every");

  await page.keyboard.press("Escape");
  const ask = page.getByRole("dialog", { name: "Discard changes?" });
  await ask.getByRole("button", { name: "Keep editing" }).click();
  await closed(ask);
  await expect(name).toHaveValue("Every");
  await button(page, "Cancel").click();
  await ask.getByRole("button", { name: "Discard" }).click();
  await closed(page.getByRole("dialog"));
  await expect(name).toHaveCount(0);
  await button(page, "Edit").click();
  await expect(name).toHaveValue("Everyday");
  // Nothing typed: no question.
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
});

test("a form that can't be saved stays and says why", async ({ page }) => {
  await open(page);
  await button(page, "Edit").click();
  await page.getByLabel("Name").fill("Taken");
  await button(page, "Save").click();
  await expect(page.getByRole("alert")).toHaveText("This name already exists.");
  // The next time it begins without the old error.
  await button(page, "Cancel").click();
  await button(page, "Discard").click();
  await button(page, "Edit").click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await page.getByLabel("Name").fill("");
  await expect(button(page, "Save")).toBeDisabled();
  await page.getByLabel("Name").fill("Mine");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByText("saved: Mine")).toBeVisible();
});

test("saving runs once, and the form can't be closed meanwhile", async ({ page }) => {
  await open(page);
  await button(page, "Edit").click();
  await page.getByLabel("Name").fill("Mine");
  await page.evaluate(() => {
    const form = document.querySelector("form")!;
    form.requestSubmit();
    form.requestSubmit();
  });
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: "Discard changes?" })).toHaveCount(0);
  await expect(page.getByText("saved: Mine")).toBeVisible();
  expect(await page.evaluate(() => (window as any).saves)).toBe(1);
});

test("a record that changed meanwhile is noticed", async ({ page }) => {
  await open(page);
  await button(page, "Edit").click();
  await page.getByLabel("Name").fill("Every");
  await expect(page.getByText("This was changed meanwhile.")).toHaveCount(0);
  await page.evaluate(() => (document.querySelectorAll("main button")[2] as HTMLElement).click());
  await expect(page.getByText("This was changed meanwhile.")).toBeVisible();
  await expect(page.getByLabel("Name")).toHaveValue("Every");
});

test("the focus goes into sheet and dialog, and back", async ({ page, browserName }) => {
  await open(page);
  await button(page, "Edit").focus();
  await page.keyboard.press("Enter");
  await expect(page.getByLabel("Name")).toBeFocused();
  const inside = () => page.evaluate(() => !!document.activeElement?.closest("[role=dialog]"));
  for (let i = 0; i < 8; i++) {
    // Safari skips buttons with Tab alone; the app window doesn't (wry sets `tabFocusesLinks`).
    await page.keyboard.press(browserName === "webkit" ? "Alt+Tab" : "Tab");
    expect(await inside()).toBe(true);
  }
  await page.keyboard.press("Escape");
  await expect(button(page, "Edit")).toBeFocused();

  await button(page, "Ask").click();
  await expect(button(page, "Cancel")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByText("answer: false")).toBeVisible();
});

test("a word has to be typed where that is asked", async ({ page }) => {
  await open(page);
  await button(page, "Ask for a word").click();
  const go = button(page, "Delete 12 transactions");
  const word = page.getByLabel('Type "delete" to go on');
  await expect(word).toBeFocused();
  await word.fill("delet");
  await expect(go).toBeDisabled();
  await word.fill("delete");
  await go.click();
  await expect(page.getByText("answer: true")).toBeVisible();
  // The next question begins empty.
  await button(page, "Ask for a word").click();
  await expect(go).toBeDisabled();
});

test("Undo stays for 10 seconds, and while the mouse is on it", async ({ page }) => {
  await page.clock.install();
  await open(page);
  const toast = page.getByRole("group", { name: "Last change" });
  await button(page, "Delete").click();
  await page.clock.runFor(9_000);
  await expect(toast).toBeVisible();
  await toast.hover();
  await page.clock.runFor(30_000);
  await expect(toast).toBeVisible();
  await page.mouse.move(0, 0);
  await page.clock.runFor(10_500);
  await expect(toast).toHaveCount(0);
  // Also while the focus is on it.
  await button(page, "Delete").click();
  await toast.getByRole("button", { name: "Undo" }).focus();
  await page.clock.runFor(30_000);
  await expect(toast).toBeVisible();

  await button(page, "Delete").click();
  await expect(page.getByRole("status").first()).toHaveText(/Deleted 1 payment/);
  await toast.getByRole("button", { name: "Undo" }).click();
  await expect(page.getByText("undone: 1")).toBeVisible();
  await expect(toast).toContainText("Undone");
  // The button is gone under the mouse and the focus: that must not hold the text.
  await page.clock.runFor(10_500);
  await expect(toast).toHaveCount(0);
  // Once only.
  await button(page, "Delete").click();
  await button(page, "Undo from outside").evaluate((b: HTMLElement) => (b.click(), b.click()));
  await expect(page.getByText("undone: 2")).toBeVisible();
  // The user decided against it: the button stays.
  await button(page, "Delete and refuse").click();
  await toast.getByRole("button", { name: "Undo" }).click();
  await expect(toast.getByRole("button", { name: "Undo" })).toBeVisible();

  await button(page, "Delete badly").click();
  await toast.getByRole("button", { name: "Undo" }).click();
  await expect(toast).toContainText("That was changed since.");
});

test("data loads again when it changed; an error never hides it", async ({ page }) => {
  await open(page, "(() => { let n = 0; return async () => { if (++n === 2) throw 'The disk is full.'; return `answer ${n}`; }; })()");
  await expect(page.getByText("data: answer 1")).toBeVisible();
  // Not its area.
  await page.evaluate(() => (window as any).look());
  await expect(page.getByRole("alert")).toHaveCount(0);
  await page.evaluate(() => (window as any).change());
  await expect(page.getByRole("alert")).toContainText("The disk is full.");
  await expect(page.getByText("data: answer 1")).toBeVisible();
  // One line above it.
  expect((await page.getByRole("alert").boundingBox())!.height).toBeLessThan(60);
  await button(page, "Try again").click();
  await expect(page.getByText("data: answer 3")).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("a slow old answer doesn't replace a newer one", async ({ page }) => {
  // The first answer comes only when the test lets it.
  await open(page, "(() => { let n = 0; return () => ++n === 1 ? new Promise((r) => (window.__first = () => r('answer 1'))) : Promise.resolve(`answer ${n}`); })()");
  // Grey shapes while waiting, but only after a moment.
  await expect(page.getByRole("status", { name: "Loading" })).toBeVisible();
  await page.evaluate(() => (window as any).change());
  await expect(page.getByText("data: answer 2")).toBeVisible();
  await page.evaluate(() => (window as any).__first());
  await page.waitForTimeout(100);
  await expect(page.getByText("data: answer 2")).toBeVisible();
});
