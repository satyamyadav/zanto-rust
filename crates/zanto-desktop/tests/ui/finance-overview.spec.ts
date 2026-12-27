import { test, expect } from "@playwright/test";
import { button, go, row, start, sumOfRows, title, toast, value } from "./finance";

test.beforeEach(({ page }) => start(page));

test("Spent, Income and Income − spent open rows with exactly that sum", async ({ page }) => {
  for (const [name, sign, chip] of [["Spent", -1, "Spending"], ["Income", 1, "Income"], ["Income − spent", 1, "Income and spending"]] as const) {
    const number = page.getByRole("region", { name: "Numbers of December 2026" }).getByRole("button", { name: new RegExp(`^${name}\\s*\\+?\\d`) });
    const shown = value((await number.innerText()).split("\n").find((l) => /\d/.test(l))!);
    await number.click();
    await expect(title(page)).toHaveText("Transactions");
    await expect(page.getByRole("list", { name: "Active filters" })).toContainText(chip);
    await expect(page.getByRole("list", { name: "Active filters" })).toContainText("December 2026");
    await expect.poll(() => sumOfRows(page)).toBe(sign * shown);
    await page.keyboard.press("ControlOrMeta+[");
    await expect(title(page)).toHaveText("Overview");
  }
});

test("each category opens rows with exactly its sum", async ({ page }) => {
  const parts = page.locator("section").filter({ has: page.getByRole("heading", { name: "Where it went" }) }).getByTitle("Show these payments");
  await expect(parts).toHaveCount(6);
  for (let i = 0; i < 6; i++) {
    const shown = value((await parts.nth(i).innerText()).match(/[\d,.]+ USD/)![0]);
    await parts.nth(i).click();
    await expect(title(page)).toHaveText("Transactions");
    await expect.poll(() => sumOfRows(page)).toBe(-shown);
    await page.keyboard.press("ControlOrMeta+[");
    await expect(title(page)).toHaveText("Overview");
  }
});

test("the months: a summary, a table, and rows with exactly that sum", async ({ page }) => {
  await expect(page.getByText("You spent 81.67 USD more than in November 2026.")).toBeVisible();
  await button(page, "Show as table").click();
  for (const [name, sign] of [["Spent in October 2026", -1], ["Income in October 2026", 1]] as const) {
    const cell = button(page, new RegExp(`^${name}`));
    const shown = value(await cell.innerText());
    await cell.click();
    await expect.poll(() => sumOfRows(page)).toBe(sign * shown);
    await page.keyboard.press("ControlOrMeta+[");
    await expect(title(page)).toHaveText("Overview");
    await button(page, "Show as table").click();
  }
  await button(page, "Show as chart").click();
  await button(page, /^November 2026: income/).click();
  await expect(page.getByRole("combobox", { name: "Month" })).toHaveValue("2026-11");
  await expect(page.getByRole("region", { name: "Numbers of November 2026" })).toBeVisible();
});

test("Left to spend is explained, step by step, and adds up", async ({ page }) => {
  await button(page, /^Left to spend/).click();
  const sheet = page.getByRole("dialog", { name: "How is this calculated?" });
  await expect(sheet).toContainText("This is not your bank balance.");
  const steps = (await sheet.getByRole("listitem").allInnerTexts()).map((t) => value(t.match(/[−\d][\d,.]* USD/)![0]));
  expect(steps).toHaveLength(4);
  const total = value((await sheet.getByText("Left to spend").locator("..").innerText()).match(/[−\d][\d,.]* USD/)![0]);
  expect(Math.round(steps.reduce((a, b) => a + b) * 100) / 100).toBe(total);
  await sheet.getByRole("button", { name: /^Spent this month/ }).click();
  await expect(title(page)).toHaveText("Transactions");
});

test("two subscriptions of the same shop stay two, and one can be sent away", async ({ page }) => {
  const list = page.locator("section").filter({ has: page.getByRole("heading", { name: "Subscriptions and monthly bills" }) });
  await expect(list.getByText("CLOUDBOX")).toHaveCount(2);
  await list.getByRole("button", { name: /^CLOUDBOX.*2\.99/ }).click();
  await expect(row(page, "CLOUDBOX")).toHaveCount(3);
  await expect(row(page, "9.99")).toHaveCount(0);
  await page.keyboard.press("ControlOrMeta+[");
  await button(page, "Not a subscription: CLOUDBOX, 2.99 USD").click();
  await expect(list.getByText("CLOUDBOX")).toHaveCount(1);
  await button(toast(page), "Undo").click();
  await expect(list.getByText("CLOUDBOX")).toHaveCount(2);
});

test("what needs the user leads there", async ({ page }) => {
  const todo = page.getByRole("region", { name: "Needs your attention" });
  await expect(todo.getByRole("button")).toHaveCount(3);
  await button(todo, "Decide").click();
  await expect(title(page)).toHaveText("Import");
  await page.keyboard.press("ControlOrMeta+[");
  // A statement for the account that has none since November.
  await button(page, "Import November 2026").click();
  await expect(page.getByText("Drop the statements of Rainy day here.")).toBeVisible();
});

test("hidden amounts are hidden everywhere on the page", async ({ page }) => {
  await button(page, "Hide amounts").click();
  await expect(page.getByRole("region", { name: "Numbers of December 2026" })).toContainText("•••");
  await expect(page.locator("main")).not.toContainText(/\d\.\d\d/);
  for (const name of await page.locator("main [aria-label]").evaluateAll((all) => all.map((e) => e.getAttribute("aria-label")))) expect(name).not.toMatch(/\d\.\d\d/);
});

test("a month without payments says where the latest are", async ({ page }) => {
  await page.clock.setFixedTime(new Date("2027-01-05T10:00:00"));
  await go(page, { kind: "overview", month: "2026-08" });
  await expect(page.getByText("Nothing in August 2026 yet. Your latest payments are from December 2026.")).toBeVisible();
  await button(page, "Show December 2026").click();
  await expect(button(page, /^Spent/).first()).toContainText("1,499.60");
});

test("another currency has its own numbers", async ({ page }) => {
  await page.getByRole("combobox", { name: "Currency" }).selectOption("EUR");
  const spent = page.getByRole("region", { name: "Numbers of December 2026" }).getByRole("button", { name: /^Spent/ });
  await expect(spent).toContainText("36.50");
  await spent.click();
  await expect.poll(() => sumOfRows(page)).toBe(-36.5);
});
