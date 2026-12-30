import { test, expect, type Page } from "@playwright/test";
import { answer, button, go, row, start, sumOfRows, title, toast, value } from "./finance";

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
  await expect(page.getByText("So far you spent 81.67 USD more than in November 2026.")).toBeVisible();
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
  // That month is over.
  await expect(page.getByText(/^You spent .* than in October 2026\.$/)).toBeVisible();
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

const line = (page: Page) => page.getByRole("group", { name: "What needs you" });

test("one line opens the list, and every row leads to exactly its thing", async ({ page }) => {
  await expect(line(page)).toContainText("7 things need you.");
  const list = page.getByRole("dialog", { name: "What needs you" });
  const rows = list.getByRole("listitem");
  const main = page.getByRole("main");
  const places = [
    ["1 statement is not counted yet", "Check", () => expect(title(page)).toHaveText("everyday-august.csv")],
    ["Euro account: your balance", "Compare", () => expect(button(page, "Use the statement")).toBeVisible()],
    ["2 questions about your payments", "Decide", () => expect(page.getByRole("group", { name: /^Is this/ })).toHaveCount(2)],
    ["1 statement has no checked balance", "Compare", () => expect(button(page, "I checked these payments")).toBeVisible()],
    ["Rainy day: your statements end", "Import November 2026", () => expect(main).toContainText("Drop the statements of Rainy day here.")],
    ["payments without a category", "Sort by shop", () => expect(title(page)).toHaveText("Sort by shop")],
    ["no backup", "Back up", () => expect(button(page, "Back up…")).toBeInViewport()],
  ] as const;
  for (const [text, name, there] of places) {
    await button(line(page), "Show").click();
    await expect(rows).toHaveCount(places.length);
    await button(rows.filter({ hasText: text }), name).click();
    await there();
    await expect(list).toHaveCount(0);
    await page.keyboard.press("ControlOrMeta+[");
    await expect(title(page)).toHaveText("Overview");
  }
});

test("several statements open their list instead of one of them", async ({ page }) => {
  await answer(page, "finance_query", (a: any, q: any) => {
    if (q.name === "overview") return { ...a, quality: { ...a.quality, heldStatements: 2 } };
    if (q.name === "statements") return { statements: a.statements.map((s: any) => (s.file === "everyday-november.pdf" ? { ...s, status: "held", currency: (window as any).__other ?? s.currency } : s)) };
    return a;
  });
  await go(page, { kind: "budgets" });
  await go(page, { kind: "overview" });
  await expect(line(page)).toContainText("7 things");
  await button(line(page), "Show").click();
  await button(page.getByRole("dialog").getByRole("listitem").filter({ hasText: "2 statements are not counted yet" }), "Check").click();
  await expect(page.getByRole("region", { name: "Statements that don't add up" }).getByRole("button", { name: /^Check / })).toHaveCount(2);
  // The Overview counts one currency: then only that one is meant.
  await page.evaluate(() => ((window as any).__other = "EUR"));
  await go(page, { kind: "overview" });
  await button(line(page), "Show").click();
  await button(page.getByRole("dialog").getByRole("listitem").filter({ hasText: "not counted yet" }), "Check").click();
  await expect(title(page)).toHaveText("everyday-august.csv");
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

test("amounts stay hidden until the setting is known, and if it can't be read", async ({ page }) => {
  const numbers = page.getByRole("region", { name: "Numbers of December 2026" });
  await expect(numbers).toContainText("1,499.60");
  await go(page, { kind: "budgets" });
  await expect(title(page)).toHaveText("Budgets");
  await answer(page, "get_settings", (a) => new Promise((done) => ((window as any).__known = () => done(a))));
  await go(page, { kind: "overview" });
  await expect(numbers).toContainText("•••");
  await expect(page.locator("main")).not.toContainText(/\d\.\d\d/);
  await page.evaluate(() => (window as any).__known());
  await expect(numbers).toContainText("1,499.60");

  await go(page, { kind: "budgets" });
  await expect(title(page)).toHaveText("Budgets");
  await answer(page, "get_settings", () => {
    throw "The settings can't be read.";
  });
  await go(page, { kind: "overview" });
  await expect(numbers).toContainText("•••");
  await expect(page.locator("main")).not.toContainText(/\d\.\d\d/);
});

test("a backup is asked for after 30 days, not before, and only if wanted", async ({ page }) => {
  // Nothing more important.
  const quiet = (a: any, q: any) =>
    q.name === "overview" ? { ...a, uncategorized: 0, quality: { matchesWaiting: 0, heldStatements: 0, uncheckedStatements: 0, gaps: [] }, accounts: a.accounts.map((x: any) => ({ ...x, question: null, importDue: false })) } : a;
  await answer(page, "finance_query", quiet);
  const open = async () => {
    await go(page, { kind: "budgets" });
    await expect(title(page)).toHaveText("Budgets");
    await go(page, { kind: "overview" });
    await expect(page.getByRole("region", { name: "Numbers of December 2026" })).toContainText("1,499.60");
  };
  // A single thing needs no list.
  const todo = line(page);
  await open();
  await expect(todo).toContainText("You have no backup of your data yet.");
  await answer(page, "get_settings", (a) => ({ ...a, lastBackup: "2026-11-20 08:00" }));
  await open();
  await expect(todo).toHaveCount(0);
  await answer(page, "get_settings", (a) => ({ ...a, lastBackup: "2026-11-19 20:00" }));
  await open();
  await expect(todo).toContainText("Your last backup is from 19 Nov 2026.");
  await button(todo, "Don't remind me").click();
  await expect(todo).toHaveCount(0);
  await open();
  await expect(todo).toHaveCount(0);
});

test("the second click of a double click sends no other subscription away", async ({ page }) => {
  const remove = page.getByRole("button", { name: /^Not a subscription/ });
  await expect(remove).toHaveCount(5);
  const next = await remove.nth(1).getAttribute("aria-label");
  const at = (await remove.first().boundingBox())!;
  const click = () => page.mouse.click(at.x + at.width / 2, at.y + at.height / 2);
  await click();
  await expect(remove).toHaveCount(4);
  await click();
  await page.waitForTimeout(100);
  await expect(remove).toHaveCount(4);
  // A moment later it works, and a key works at once.
  await button(page, next!).click();
  await expect(remove).toHaveCount(3);
  await remove.first().focus();
  await page.keyboard.press("Enter");
  await expect(remove).toHaveCount(2);
  await expect(page.locator(":focus")).toHaveRole("listitem");
});

test("Import it at a gap has the account chosen, and the focus goes on after I know", async ({ page }) => {
  await go(page, { kind: "accounts" });
  const why = page.getByRole("group", { name: "What may change these numbers" });
  const list = page.getByRole("dialog", { name: "What may change these numbers" });
  const gap = list.getByRole("listitem").filter({ hasText: "Euro account: a statement may be missing" });
  // The same on each of these pages, and all of the Overview but shops and backup.
  for (const kind of ["transactions", "budgets", "accounts"]) {
    await go(page, { kind });
    await expect(why).toContainText("6 things");
  }
  await expect(why).toContainText("6 things may still change these numbers.");
  await button(why, "Show").click();
  await button(gap, "Import it").click();
  await expect(page.getByText("Drop the statements of Euro account here.")).toBeVisible();
  await page.keyboard.press("ControlOrMeta+[");
  await button(why, "Show").focus();
  await page.keyboard.press("Enter");
  // The dialog first takes the focus itself.
  await expect(list.locator(":focus")).toHaveCount(1);
  await button(gap, "I know").focus();
  await page.keyboard.press("Enter");
  await expect(gap).toHaveCount(0);
  await expect(list.locator(":focus")).toHaveCount(1);
  await page.keyboard.press("Escape");
  await expect(why).toContainText("5 things may still change these numbers.");
  await expect(button(why, "Show")).toBeFocused();
});
