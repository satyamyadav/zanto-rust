import { test, expect, type Page } from "@playwright/test";
import { button, go, start, title } from "./finance";

/** Not "You spent more than came in" below a number. */
const SENTENCE = /you spent .* in \w+ \d{4}\.$/i;
const chart = (page: Page) => page.getByRole("group", { name: "Months" });
const columns = async (page: Page) => (await chart(page).getByRole("button").allInnerTexts()).map((t) => t.trim());
const column = (page: Page, month: string) => chart(page).getByRole("button", { name: new RegExp(`^${month}`) });
const current = (page: Page) => chart(page).locator("[aria-current]");

/** One account with these payments, "2026-11-10" and 40: money out. */
async function paid(page: Page, ...payments: [string, number][]) {
  await start(page, { __mockEmpty: true });
  await page.evaluate(async (payments) => {
    const { commands } = (window as any).app;
    const act = (name: string, args: object) => commands.finance_action({ name, args });
    const { id } = await act("save_account", { name: "Bank", type: "checking", currency: "USD" });
    for (const [date, amount] of payments) await act("add_transaction", { accountId: id, direction: "out", name: "Tea", amount, date });
  }, payments);
}
const open = async (page: Page, month: string) => {
  await go(page, { kind: "overview", month });
  await expect(page.getByRole("region", { name: /^Numbers of/ })).toBeVisible();
  await expect(page.getByRole("combobox", { name: "Month" })).toHaveValue(month);
};

test("every month of the chart can be opened, and all columns stay", async ({ page }) => {
  await start(page);
  const all = await columns(page);
  expect(all.at(-1)).toBe("Dec");
  expect(all.length).toBeGreaterThan(2);
  const names = await chart(page).getByRole("button").evaluateAll((b) => b.map((x) => x.getAttribute("aria-label")!.split(":")[0]));
  for (const name of [...names, ...[...names].reverse()]) {
    await column(page, name).click();
    await expect(page.getByRole("region", { name: `Numbers of ${name}` })).toBeVisible();
    expect(await columns(page), name).toEqual(all);
    await expect(current(page)).toHaveAccessibleName(new RegExp(`^${name}`));
    await expect(page.getByText(/^So far you spent/)).toHaveCount(name === "December 2026" ? 1 : 0);
  }
});

test("the table shows the same months, whichever is open", async ({ page }) => {
  await start(page);
  await button(page, "Show as table").click();
  const months = page.locator("tbody th button");
  const all = await months.allInnerTexts();
  expect(all[0]).toBe("December 2026");
  await months.filter({ hasText: "October 2026" }).click();
  await expect(page.getByRole("region", { name: "Numbers of October 2026" })).toBeVisible();
  await expect(months).toHaveText(all);
});

test("the sentence compares the open month with the one before it, also in the first column", async ({ page }) => {
  await paid(page, ["2026-06-10", 70], ["2026-07-10", 50], ["2026-10-10", 40], ["2026-12-10", 10]);
  await open(page, "2026-12");
  await expect(page.getByText("So far you spent 10.00 more than in November 2026.")).toBeVisible();
  await open(page, "2026-10");
  await expect(page.getByText("You spent 40.00 more than in September 2026.")).toBeVisible();
  // July is the first column. June is not in the chart.
  await column(page, "July 2026").click();
  await expect(page.getByText("You spent 20.00 less than in June 2026.")).toBeVisible();
  expect(await columns(page)).toEqual(["Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]);
  // Older than the six: the block before, and nothing before the first payment.
  await open(page, "2026-06");
  await expect(chart(page)).toHaveCount(0);
});

test("the first month with payments has no sentence", async ({ page }) => {
  await paid(page, ["2026-11-10", 40], ["2026-12-10", 10]);
  await open(page, "2026-12");
  await column(page, "November 2026").click();
  await expect(page.getByRole("region", { name: "Numbers of November 2026" })).toBeVisible();
  expect(await columns(page)).toEqual(["Nov", "Dec"]);
  await expect(page.getByText(SENTENCE)).toHaveCount(0);
});

test("old data: the chart ends with the newest payments and stays there", async ({ page }) => {
  await paid(page, ["2026-07-10", 70], ["2026-08-10", 50], ["2026-09-10", 40]);
  await open(page, "2026-12");
  const all = ["Jul", "Aug", "Sep"];
  expect(await columns(page)).toEqual(all);
  await expect(current(page)).toHaveCount(0);
  // Nothing in December and nothing in November: nothing to say.
  await expect(page.getByText(SENTENCE)).toHaveCount(0);
  for (const month of ["September 2026", "July 2026"]) {
    await column(page, month).click();
    await expect(current(page)).toHaveAccessibleName(new RegExp(`^${month}`));
    expect(await columns(page), month).toEqual(all);
  }
  await expect(title(page)).toHaveText("Overview");
});

/** The month `n` months after December 2026, which is "this month" of the mock. */
const month = (n: number) => new Date(Date.UTC(2026, 11 + n, 1)).toISOString().slice(0, 7);
const range = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, i) => month(from + i));
/** The six months the mock answers with when `m` is open. */
const six = (page: Page, m: string) =>
  page.evaluate(async (m) => (await (window as any).app.commands.finance_query({ name: "overview", args: { month: m } })).byMonth.map((x: { month: string }) => x.month as string), m);
/** Opens `m`, then every month of its chart. */
async function stays(page: Page, m: string) {
  const shown = await six(page, m);
  expect(shown).toContain(m);
  for (const other of shown) expect(await six(page, other), `${m}, then ${other}`).toEqual(shown);
}
/** One payment on the 10th of each of these months, counted from December 2026. */
const history = (page: Page, ...months: number[]) => paid(page, ...months.map((n): [string, number] => [`${month(n)}-10`, 10]));

// The same cases as in Rust: apps/finance/tests/overview.rs.
test("opening a month of the chart never moves it", async ({ page }) => {
  await history(page, ...Array.from({ length: 20 }, (_, i) => -i), 14);
  for (let n = -19; n <= 14; n++) await stays(page, month(n));
  for (const open of [0, -5]) expect(await six(page, month(open)), `${open}`).toEqual(range(-5, 0));
  for (const open of [-6, -11]) expect(await six(page, month(open)), `${open}`).toEqual(range(-11, -6));
  expect(await six(page, month(-12))).toEqual(range(-17, -12));
  for (const open of [1, 6]) expect(await six(page, month(open)), `${open}`).toEqual(range(1, 6));
  expect(await six(page, month(7))).toEqual(range(7, 12));
  expect(await six(page, month(14))).toEqual(range(13, 18));
});

test("with old data the blocks are counted from the newest payments", async ({ page }) => {
  await history(page, ...Array.from({ length: 20 }, (_, i) => -4 - i));
  for (let n = -23; n <= -4; n++) await stays(page, month(n));
  expect(await six(page, month(-10))).toEqual(range(-15, -10));
  for (const open of [0, -3]) expect(await six(page, month(open)), `${open}`).toEqual(range(-9, -4));
});

test("an older block stays on screen, and its first month is compared with the one before", async ({ page }) => {
  await history(page, ...Array.from({ length: 20 }, (_, i) => -i));
  // Open the last month of the block before the newest one: June 2026, with January to June.
  await open(page, "2026-06");
  const block = ["Jan", "Feb", "Mar", "Apr", "May", "Jun"];
  expect(await columns(page)).toEqual(block);
  for (const name of ["January", "March", "June"]) {
    await column(page, `${name} 2026`).click();
    await expect(current(page)).toHaveAccessibleName(new RegExp(`^${name} 2026`));
    expect(await columns(page), name).toEqual(block);
  }
  await column(page, "January 2026").click();
  await expect(page.getByText("You spent as much as in December 2025.")).toBeVisible();
});
