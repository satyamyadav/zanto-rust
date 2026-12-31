// The block that the tool `report` draws (spec 12, "The block").
import { test, expect, type Locator, type Page } from "@playwright/test";
import { load } from "./app";
import * as blocks from "./report-blocks";
import { button, chatColumn, start, title } from "./finance";

const ON = { assistant: { on: true, provider: "ollama", model: "mock-small" } };
const menu = (page: Page) => page.getByRole("navigation", { name: "Main menu" });

async function draw(page: Page, drawn: object[], settings: object = {}) {
  await start(page, { __mockDelay: 0, __mockSettings: { ...ON, ...settings }, __mockBlocks: drawn });
  await button(menu(page), "New chat").click();
  await page.getByRole("textbox", { name: "Message" }).fill("report");
  await page.getByRole("textbox", { name: "Message" }).press("Enter");
  await expect(chatColumn(page)).toContainText("Here it is.");
}
const figure = (page: Page, block: { title: string }) => page.getByRole("figure", { name: block.title });
/** What can be read of it: the texts, what is read out and what a pointer shows. */
const readable = (at: Locator) =>
  at.evaluate((e) => [e.textContent, ...[...e.querySelectorAll("[title], [aria-label]")].flatMap((x) => [x.getAttribute("title"), x.getAttribute("aria-label")])].join("\n"));
const bars = (page: Page, block: { title: string }) => figure(page, block).locator("[data-bar]");

test("flat bars: name and amount, largest first, a refund group last with no bar", async ({ page }) => {
  await draw(page, [blocks.byCategory]);
  const items = figure(page, blocks.byCategory).getByRole("list", { name: blocks.byCategory.title }).getByRole("listitem");
  await expect(items).toHaveText([
    /^\s*Rent\s*1,450\.00 EUR\s*$/, /^\s*Groceries\s*412\.30 EUR\s*$/, /^\s*Eating out\s*188\.50 EUR\s*$/, /^\s*Transport\s*96\.00 EUR\s*$/,
    /^\s*Utilities\s*84\.20 EUR\s*$/, /^\s*All others \(2\)\s*41\.75 EUR\s*$/, /^\s*Shopping\s*−25\.00 EUR\s*$/,
  ]);
  await expect(bars(page, blocks.byCategory)).toHaveCount(6);
  await expect(items.last().locator("[data-bar]")).toHaveCount(0);
});

test("the notes stand under the title, and the doubts open as a list", async ({ page }) => {
  await draw(page, [blocks.byCategory]);
  const card = figure(page, blocks.byCategory);
  await expect(card.getByText("Shown: November 2026. I didn't get the time you asked for.")).toBeVisible();
  await expect(card.getByText("Also 1,200.00 AED spent, not in this chart.")).toBeVisible();
  const doubts = button(card, "3 things may still change these numbers");
  await expect(doubts).toHaveAttribute("aria-expanded", "false");
  await expect(card.getByText("1 statement is held and not counted.")).toHaveCount(0);
  await doubts.press("Enter");
  await expect(doubts).toHaveAttribute("aria-expanded", "true");
  await expect(card.getByText("1 statement is held and not counted.")).toBeVisible();
});

test("a chart as its table has every row, and Copy has them too", async ({ page, context, browserName }) => {
  await draw(page, [blocks.byCategory]);
  const card = figure(page, blocks.byCategory);
  await button(card, "Show as table").click();
  const rows = card.getByRole("row");
  await expect(rows.first()).toHaveText(/Category\s*Spent \(EUR\)/);
  await expect(rows).toHaveCount(9);
  await expect(card.getByRole("cell", { name: "1,450.00", exact: true })).toBeVisible();
  await expect(card.getByRole("cell", { name: "−25.00", exact: true })).toBeVisible();
  await expect(card).not.toContainText("All others");
  test.skip(browserName !== "chromium", "only Chrome lets a test read the clipboard");
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await button(card, `Copy ${blocks.byCategory.title}`).click();
  const copied = await page.evaluate(() => navigator.clipboard.readText());
  expect(copied).toContain("Category\tSpent (EUR)\nRent\t1450");
  expect(copied).toContain("Health\t11.75");
});

test("upright bars: every month named, the axis and each month in money", async ({ page }) => {
  await draw(page, [blocks.byMonth]);
  const card = figure(page, blocks.byMonth);
  await expect(card.locator("[data-months] > div")).toHaveCount(12);
  await expect(card.locator("[data-months]")).toHaveText(/Dec.*’25.*Jan.*’26.*Feb.*Mar.*Apr.*May.*Jun.*Jul.*Aug.*Sep.*Oct.*Nov/s);
  await expect(card.locator("[data-axis]")).toContainText("4,000.00");
  await expect(card.locator("[data-axis]")).toContainText("2,000.00");
  await expect(bars(page, blocks.byMonth)).toHaveCount(11);
  // What the reader hears, what the pointer shows, and the line above.
  const march = button(card, "March 2026: 2,240.15 EUR");
  await expect(march).toHaveAttribute("title", "March 2026: 2,240.15 EUR");
  await expect(button(card, "December 2025: no data")).toHaveCount(1);
  await expect(card.locator("p").filter({ hasText: "November 2026: 2,247.75 EUR" })).toBeVisible();
  await march.focus();
  await expect(card.locator("p").filter({ hasText: "March 2026: 2,240.15 EUR" })).toBeVisible();
});

test("balances by month are a line that breaks where nobody knows", async ({ page }) => {
  await draw(page, [blocks.balanceMonths]);
  const card = figure(page, blocks.balanceMonths);
  await expect(card.locator("polyline")).toHaveCount(2);
  await expect(card.locator("[data-point]")).toHaveCount(5);
  await expect(card.locator("[data-bar]")).toHaveCount(0);
  await expect(card.locator("[data-axis]")).toContainText("−1,000.00");
  await expect(button(card, "August 2026: unknown")).toHaveCount(1);
  await expect(card.getByText("Not exact: the balance of Old card is unknown.")).toBeVisible();
});

test("a table writes money, cuts long names and has the whole one on hover", async ({ page }) => {
  await draw(page, [blocks.table]);
  const card = figure(page, blocks.table);
  await expect(card.getByRole("cell", { name: "1,204.50", exact: true })).toBeVisible();
  await expect(card.getByRole("cell", { name: "−4.50", exact: true })).toBeVisible();
  await expect(card.getByTitle(`${blocks.LONG}Cooperative of Testville`)).toHaveText(blocks.LONG.trim());
});

test("budgets: budget, spent, left or over", async ({ page }) => {
  await draw(page, [blocks.budgets]);
  const rows = figure(page, blocks.budgets).getByRole("row");
  await expect(rows.nth(0)).toHaveText(/^\s*Category\s*Budget\s*Spent\s*Left or over\s*$/);
  await expect(rows.nth(1)).toHaveText(/^\s*Eating out\s*150\.00\s*188\.50\s*38\.50 over\s*$/);
  await expect(rows.nth(2)).toHaveText(/^\s*Groceries\s*450\.00\s*412\.30\s*37\.70 left\s*$/);
  await expect(figure(page, blocks.budgets).getByText("Amounts in EUR")).toBeVisible();
});

test("balances: unknown, not exact at the total, and the note of an old balance", async ({ page }) => {
  await draw(page, [blocks.balances]);
  const card = figure(page, blocks.balances);
  await expect(card.getByRole("row").filter({ hasText: "Old card" }).first().getByRole("cell").last()).toHaveText("unknown");
  await expect(card.getByRole("row").filter({ hasText: "Total" })).toContainText("Not exact: the balance of Old card is unknown.");
  // Said once, at the total.
  await expect(card.getByText("Not exact:")).toHaveCount(1);
  await expect(card.getByText("Includes Fixed deposit, last typed on 3 Mar 2026.")).toBeVisible();
});

test("a single number is money, with not exact under it", async ({ page }) => {
  await draw(page, [blocks.number]);
  const card = figure(page, blocks.number);
  await expect(card.locator("dd")).toHaveText("6,970.35");
  await expect(card.locator("dl + p")).toHaveText("Not exact: the balance of Old card is unknown.");
  await expect(card.getByText("Shown: all accounts.")).toBeVisible();
});

test('"Hide amounts" hides numbers, axis and tooltips; bars, names, months and counts stay', async ({ page }) => {
  const drawn = [blocks.byCategory, blocks.byMonth, blocks.budgets, blocks.number];
  await draw(page, drawn, { hideAmounts: true });
  for (const block of drawn) {
    const card = figure(page, block);
    await expect(card).toContainText("•••");
    // No amount: two decimals nowhere, also not in what is read out or shown on hover.
    expect(await readable(card)).not.toMatch(/\d[.,]\d\d(?!\d)/);
  }
  await expect(bars(page, blocks.byCategory)).toHaveCount(6);
  await expect(bars(page, blocks.byMonth)).toHaveCount(11);
  await expect(figure(page, blocks.byCategory)).toContainText("Groceries");
  await expect(figure(page, blocks.byCategory)).toContainText("All others (2)");
  await expect(figure(page, blocks.byCategory)).toContainText("Also ••• AED spent, not in this chart.");
  await expect(figure(page, blocks.byCategory)).toContainText("3 things may still change these numbers");
  await expect(button(figure(page, blocks.byMonth), "March 2026: ••• EUR")).toHaveAttribute("title", "March 2026: ••• EUR");
  await expect(figure(page, blocks.byMonth).locator("[data-axis]")).toContainText("•••");
});

test('"Open" shows the rows behind the block on Transactions, and is not there without them', async ({ page }) => {
  await draw(page, [blocks.byCategory, blocks.balances]);
  await expect(button(figure(page, blocks.balances), `Open ${blocks.balances.title} beside the chat`)).toHaveCount(0);
  await load(page);
  await button(figure(page, blocks.byCategory), `Open ${blocks.byCategory.title} beside the chat`).click();
  await expect(title(page)).toHaveText("Transactions");
  expect(await page.evaluate(() => (window as any).app.nav.page.filter)).toEqual(blocks.filter);
});

test('"Open" of a block saved before "exactRows" shows the card, not other rows', async ({ page }) => {
  const { exactRows, ...data } = blocks.byCategory.data as Record<string, unknown>;
  const old = { ...blocks.byCategory, data };
  // A shop's block has no filter that finds its rows.
  const shop = { ...blocks.table, data: { ...blocks.table.data, filter: null, exactRows: false } };
  await draw(page, [old, shop]);
  await expect(button(figure(page, shop), `Open ${shop.title} beside the chat`)).toHaveCount(0);
  await load(page);
  await button(figure(page, old), `Open ${old.title} beside the chat`).click();
  expect(await page.evaluate(() => (window as any).app.nav.page.kind)).toBe("card");
});

test('"Show as table" says how many rows it leaves out', async ({ page }) => {
  const note = "3 more rows are not shown.";
  const block = { ...blocks.byCategory, data: { ...blocks.byCategory.data, all: { ...(blocks.byCategory.data as any).all, note } } };
  await draw(page, [block]);
  const card = figure(page, block);
  await expect(card.getByText(note)).toHaveCount(0);
  await button(card, "Show as table").click();
  await expect(card.getByText(note)).toBeVisible();
});

test("two months as flat bars: a month before the data says no data", async ({ page }) => {
  const series = [
    { name: "August 2025 (EUR)", values: [null] },
    { name: "October 2025 (EUR)", values: [12] },
  ];
  const block = { ...blocks.byCategory, data: { ...blocks.byCategory.data, labels: ["Groceries"], series, all: undefined } };
  await draw(page, [block]);
  const item = figure(page, block).getByRole("listitem");
  await expect(item).toContainText("no data");
  await expect(item).not.toContainText("unknown");
});

test("flat bars are as long as their amounts; a minus amount has none", async ({ page }) => {
  const values = [300, 75, 30, -120];
  const data = { ...blocks.byCategory.data, labels: ["A", "B", "C", "D"], series: [{ name: "Spent (EUR)", values }], all: undefined };
  const block = { ...blocks.byCategory, data };
  await draw(page, [block]);
  const shares = await figure(page, block).getByRole("listitem").evaluateAll((items) =>
    items.map((item) => {
      const bar = item.querySelector("[data-bar]");
      return bar ? bar.getBoundingClientRect().width / bar.parentElement!.getBoundingClientRect().width : null;
    }),
  );
  expect(shares[3]).toBeNull();
  for (const [at, share] of shares.slice(0, 3).entries()) expect(share!).toBeCloseTo(values[at] / 300, 2);
});

/** The axis and the bars of upright bars, as drawn: each label with the height of its middle,
 * each bar with its ends. */
const measured = (card: Locator) =>
  card.evaluate((e) => {
    const box = (x: Element) => x.getBoundingClientRect();
    return {
      labels: [...e.querySelectorAll("[data-axis] > div:not(.invisible)")].map((l) => ({
        value: Number(l.textContent!.replace("−", "-").replace(/,/g, "")),
        y: box(l).top + box(l).height / 2,
      })),
      bars: [...e.querySelectorAll("[data-bar]")].map((b) => ({ top: box(b).top, bottom: box(b).bottom })),
    };
  });

/** Every label and every bar stands on one scale, from the line of 0. */
async function expectOneScale(card: Locator, values: number[]) {
  const { labels, bars } = await measured(card);
  const zero = labels.find((l) => l.value === 0)!.y;
  const far = labels.reduce((a, b) => (Math.abs(b.value) > Math.abs(a.value) ? b : a));
  const scale = (zero - far.y) / far.value;
  expect(new Set(labels.map((l) => l.value)).size).toBe(labels.length);
  for (const l of labels) expect(Math.abs(zero - l.value * scale - l.y), `label ${l.value}`).toBeLessThan(1.5);
  const drawn = values.filter((v) => v !== 0);
  expect(bars).toHaveLength(drawn.length);
  for (const [at, v] of drawn.entries()) {
    expect(Math.abs(bars[at].top - (zero - Math.max(0, v) * scale)), `top of ${v}`).toBeLessThan(1.5);
    expect(Math.abs(bars[at].bottom - (zero - Math.min(0, v) * scale)), `bottom of ${v}`).toBeLessThan(1.5);
  }
  return labels.map((l) => l.value);
}

const months = (currency: string, values: number[]) => ({
  ...blocks.byMonth,
  data: {
    ...blocks.byMonth.data,
    currency,
    labels: (blocks.byMonth.data as any).labels.slice(0, values.length),
    months: (blocks.byMonth.data as any).months.slice(0, values.length),
    series: [{ name: `Spent (${currency})`, values }],
  },
});

test("upright bars are as high as their amounts, above and below 0, and the axis says where", async ({ page }) => {
  const values = [750, 300, -120, 0, 40];
  const block = months("EUR", values);
  await draw(page, [block]);
  await expectOneScale(figure(page, block), values);
});

test("the axis labels a line only with the value it stands for", async ({ page }) => {
  // Yen have no parts: half of 5 is no line.
  const values = [5, 3, 1];
  const block = months("JPY", values);
  await draw(page, [block]);
  const labels = await expectOneScale(figure(page, block), values);
  expect(labels).toEqual([5, 3, 0]);
});

test("saved to the Library, it is the same block with its date, and hides too", async ({ page }) => {
  await draw(page, [blocks.byCategory]);
  await button(figure(page, blocks.byCategory), `Save ${blocks.byCategory.title} to Library`).click();
  await button(menu(page), "Library").click();
  await page.getByText(blocks.byCategory.title, { exact: true }).last().click();
  const saved = page.locator("main").last();
  await expect(saved.getByText("From your data on 20 Dec 2026")).toBeVisible();
  await expect(saved.getByText("Also 1,200.00 AED spent, not in this chart.")).toBeVisible();
  await expect(saved.getByRole("list", { name: blocks.byCategory.title }).getByRole("listitem")).toHaveCount(7);
  await load(page);
  await page.evaluate(() => ((window as any).app.assistant.hideAmounts = true));
  await expect(saved.getByText("Also ••• AED spent, not in this chart.")).toBeVisible();
  expect(await readable(saved)).not.toMatch(/\d[.,]\d\d(?!\d)/);
  await expect(saved.locator("[data-bar]")).toHaveCount(6);
});

test("360 px wide: the block stays inside the window", async ({ page }) => {
  await draw(page, [blocks.byMonth, blocks.byCategory, blocks.budgets]);
  // The menu is 232 px wide: 360 px are left for the chat.
  await page.setViewportSize({ width: 232 + 360, height: 800 });
  for (const block of [blocks.byMonth, blocks.byCategory, blocks.budgets]) {
    const box = (await figure(page, block).boundingBox())!;
    expect(box.x + box.width).toBeLessThanOrEqual(232 + 360);
    // Nothing sticks out of the card; a wide table scrolls in its own region.
    expect(await figure(page, block).evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(0);
  }
  // No month runs into the next, and the budgets need no scrolling.
  const months = await figure(page, blocks.byMonth).locator("[data-months] > div > div").evaluateAll((all) =>
    all.map((m) => m.getBoundingClientRect()).filter((m, i, boxes) => i > 0 && m.left < boxes[i - 1].right + 1).length,
  );
  expect(months).toBe(0);
  const scrolls = await figure(page, blocks.budgets).getByRole("region").evaluate((e) => e.scrollWidth - e.clientWidth);
  expect(scrolls).toBeLessThanOrEqual(0);
});

test("a chart of the model has as its table what it draws, whatever else its data holds", async ({ page }) => {
  const all = { labels: ["Hidden"], series: [{ name: "Other", values: [9] }] };
  const data = { type: "bar", labels: ["Lisbon"], series: [{ name: "Days", values: [4] }], all };
  const trips = { kind: "chart", title: "Trips", origin: "assistant", hasFinance: false, data };
  await draw(page, [trips]);
  const card = figure(page, trips);
  await button(card, "Show as table").click();
  await expect(card.getByRole("row")).toHaveText([/Days/, /^\s*Lisbon\s*4\s*$/]);
});
