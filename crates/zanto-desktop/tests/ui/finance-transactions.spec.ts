import { test, expect, type Page } from "@playwright/test";
import { closed } from "./app";
import { answer, button, go, row, start, title, toast } from "./finance";

test.beforeEach(async ({ page }) => {
  await start(page);
  await go(page, { kind: "transactions" });
  await expect(row(page, "HARBOR DENTAL")).toBeVisible();
});
const chips = "Active filters";

test("a payment from last month is found by month and name", async ({ page }) => {
  await button(page, "Earlier month").click();
  await button(page, "Earlier month").click();
  await expect(page.getByRole("combobox", { name: "Month" })).toHaveValue("2026-11");
  await page.getByRole("searchbox").fill("dental");
  await expect(page.getByText("1 payment", { exact: true })).toBeVisible();
  await expect(row(page, "HARBOR DENTAL")).toContainText("−140.00 USD");
  await button(page, 'Remove filter: "dental"').click();
  await expect(page.getByRole("searchbox")).toHaveValue("");
  await page.getByRole("searchbox").fill("nothing like this");
  await expect(page.getByText("No payment fits these filters.")).toBeVisible();
  await button(page, "Clear all filters").click();
  await expect(page.getByRole("list", { name: chips })).toHaveCount(0);
  // An amount is found, too.
  await page.getByRole("searchbox").fill("140");
  await expect(row(page, "HARBOR DENTAL")).toBeVisible();
});

test("the filters: days, account, category and kind", async ({ page }) => {
  await button(page, "Filter").click();
  const filter = page.getByRole("group", { name: "Filter" });
  await filter.getByRole("combobox", { name: "Account" }).selectOption({ label: "Everyday" });
  await filter.getByRole("combobox", { name: "Category" }).selectOption({ label: "No category" });
  await expect(page.getByText("6 payments", { exact: true })).toBeVisible();
  await filter.getByRole("combobox", { name: "Kind" }).selectOption({ label: "Not counted" });
  await expect(row(page, "LOAN TO A FRIEND")).toBeVisible();
  await expect(page.getByText("1 payment", { exact: true })).toBeVisible();
  await button(page, "Clear all").click();
  await filter.getByLabel("From").fill("2026-12-15");
  await expect(page.getByRole("list", { name: chips })).toContainText("from 15 Dec 2026");
  await expect(page.getByText("4 payments", { exact: true })).toBeVisible();
  await expect(page.getByRole("combobox", { name: "Month" })).toHaveValue("other");
});

test("the category is corrected in the list, then always for this shop", async ({ page }) => {
  await page.getByRole("combobox", { name: "Category of CORNER KIOSK 77" }).selectOption("Groceries");
  await expect(toast(page)).toContainText("1 payment moved to Groceries");
  const offer = page.getByRole("group", { name: "Always for this shop?" });
  await expect(offer).toContainText("Always use Groceries for");
  await button(offer, "Always").click();
  await expect(page.getByRole("combobox", { name: "Category of Corner kiosk", exact: true })).toHaveValue("Groceries");
  await button(toast(page), "Undo").click();
  await expect(page.getByRole("combobox", { name: "Category of Corner kiosk", exact: true })).toHaveValue("");
});

test("amount, date, account and category are corrected in the sheet", async ({ page }) => {
  await button(page, "HARBOR DENTAL").click();
  const sheet = page.getByRole("dialog", { name: "Payment" });
  await expect(sheet).toContainText("From everyday-november.pdf, page 1, line 17");
  await sheet.getByLabel("Amount (USD)").fill("oops");
  await expect(sheet.getByRole("alert")).toHaveText("Type an amount like 12.50.");
  await expect(button(sheet, "Save")).toBeDisabled();
  await sheet.getByLabel("Amount (USD)").fill("1,150.25");
  await sheet.getByLabel("Date").fill("2026-12-10");
  await sheet.getByRole("combobox", { name: "Account" }).selectOption({ label: "Rainy day" });
  await sheet.getByRole("combobox", { name: "Category" }).selectOption("Insurance");
  await button(sheet, "Save").click();
  await expect(sheet).toHaveCount(0);
  const changed = row(page, "HARBOR DENTAL");
  await expect(changed).toContainText("−1,150.25 USD");
  await expect(changed).toContainText("Rainy day");
  await expect(changed.getByRole("combobox")).toHaveValue("Insurance");
  // It went far down: the focus is on the one now in its place, in view.
  await expect(page.locator("[data-name]:focus")).toBeInViewport();
  await button(toast(page), "Undo").click();
  await expect(changed).toContainText("−140.00 USD");
});

test("a payment is added, with a rule, and deleted", async ({ page }) => {
  await button(page, "Add a payment").click();
  const sheet = page.getByRole("dialog", { name: "Add a payment" });
  await sheet.getByLabel("Amount").fill("7,50");
  await sheet.getByLabel("Name", { exact: true }).fill("Green basket market");
  await expect(button(sheet, "Add")).toBeDisabled();
  await sheet.getByRole("combobox", { name: "Account" }).selectOption({ label: "Wallet" });
  await button(sheet, "Add").click();
  await expect(toast(page)).toContainText("A rule put it in Groceries.");
  await expect(row(page, "Green basket market")).toContainText("−7.50 USD");
  // The next one begins empty.
  await button(page, "Add a payment").click();
  await expect(sheet.getByLabel("Name", { exact: true })).toHaveValue("");
  await expect(sheet.getByLabel("Amount")).toHaveValue("");
  await button(sheet, "Close").click();
  await button(page, "Green basket market").click();
  await button(page.getByRole("dialog"), "Delete").click();
  await expect(row(page, "Green basket market")).toHaveCount(0);
  await button(toast(page), "Undo").click();
  await expect(row(page, "Green basket market")).toHaveCount(1);
});

test("all found are selected, sorted, and undone", async ({ page }) => {
  await page.getByRole("searchbox").fill("green basket");
  await expect(page.getByText("9 payments", { exact: true })).toBeVisible();
  await page.getByRole("checkbox", { name: "Select all shown" }).check();
  await expect(page.getByText("9 selected")).toBeVisible();
  await page.getByRole("combobox", { name: "Category for the selected payments" }).selectOption("Shopping");
  await expect(toast(page)).toContainText("9 payments moved to Shopping");
  await expect(page.getByText("9 selected")).toHaveCount(0);
  await expect(page.getByRole("combobox", { name: /^Category of green basket/i }).first()).toHaveValue("Shopping");
  await button(toast(page), "Undo").click();
  await expect(page.getByRole("combobox", { name: /^Category of green basket/i }).first()).toHaveValue("Groceries");
});

test("more than 20 at once asks first", async ({ page }) => {
  await page.getByRole("checkbox", { name: "Select all shown" }).check();
  await button(page, "Delete").click();
  const question = page.getByRole("dialog", { name: "Delete 58 payments?" });
  await button(question, "Cancel").click();
  await closed(question);
  await expect(page.getByText("58 selected")).toBeVisible();
  await button(page, "Delete").click();
  await button(question, "Delete 58 payments").click();
  await expect(page.getByText("Every payment from your statements, to search, sort and correct.")).toBeVisible();
  await button(toast(page), "Undo").click();
  await button(page.getByRole("dialog"), "Undo").click();
  await expect(page.getByText("58 payments", { exact: true })).toBeVisible();
});

test("a transfer to a payment that is there", async ({ page }) => {
  await button(page, "BLUE CARD BILL").click();
  await button(page, "This is a transfer…").click();
  const sheet = page.getByRole("dialog", { name: "Where did it go?" });
  await expect(button(sheet, "Save as transfer")).toBeDisabled();
  await sheet.getByRole("radio", { name: /PAYMENT RECEIVED, THANK YOU/ }).check();
  await button(sheet, "Save as transfer").click();
  await expect(row(page, "BLUE CARD BILL")).toContainText("To Blue card");
  await expect(row(page, "PAYMENT RECEIVED")).toContainText("From Everyday");
  // And apart again, from the other side.
  await button(page, "PAYMENT RECEIVED, THANK YOU").click();
  await expect(page.getByRole("dialog").getByLabel("Amount (USD)")).toBeDisabled();
  await button(page.getByRole("dialog"), "Not a transfer").click();
  await expect(row(page, "BLUE CARD BILL").getByRole("combobox")).toBeVisible();
});

test("a transfer to another account, also in another currency", async ({ page }) => {
  await button(page, "CORNER KIOSK 77").click();
  await button(page, "This is a transfer…").click();
  const sheet = page.getByRole("dialog", { name: "Where did it go?" });
  await sheet.getByRole("radio", { name: /Another account of mine/ }).check();
  await sheet.getByRole("combobox", { name: "Which account?" }).selectOption({ label: "Euro account (EUR)" });
  await expect(button(sheet, "Save as transfer")).toBeDisabled();
  await sheet.getByLabel("How much arrived (EUR)?").fill("15");
  await button(sheet, "Save as transfer").click();
  await expect(row(page, "CORNER KIOSK 77").filter({ hasText: "+15.00 EUR" })).toContainText("From Everyday");
  await expect(row(page, "CORNER KIOSK 77").filter({ hasText: "−17.30 USD" })).toContainText("To Euro account");
});

test("a transfer to a place outside", async ({ page }) => {
  await button(page, "MUSEUM NORD").click();
  await button(page, "This is a transfer…").click();
  await page.getByRole("radio", { name: /A place that isn't in zanto/ }).check();
  await button(page, "Save as transfer").click();
  await expect(row(page, "MUSEUM NORD")).toContainText("Transfer");
  await expect(row(page, "MUSEUM NORD").getByRole("combobox")).toHaveCount(0);
});

test("what doesn't count is said, and can count again", async ({ page }) => {
  await button(page, "LOAN TO A FRIEND").click();
  const sheet = page.getByRole("dialog");
  await expect(sheet).toContainText("The balance of Everyday still includes it.");
  await button(sheet, "Count this again").click();
  await expect(button(sheet, "Don't count this")).toBeVisible();
  await button(sheet, "Close").click();
  await expect(row(page, "LOAN TO A FRIEND").getByRole("combobox")).toBeVisible();
});

test("a change made meanwhile is noticed", async ({ page }) => {
  await button(page, "HARBOR DENTAL").click();
  await page.evaluate(async () => {
    const { ipc } = (window as any).app;
    await ipc.financeAction("update_transaction", { id: 34, set: { amount: 99 } });
  });
  const sheet = page.getByRole("dialog");
  await expect(sheet).toContainText("This was changed meanwhile.");
  await button(sheet, "Load the new version").click();
  await expect(sheet.getByLabel("Amount (USD)")).toHaveValue("99.00");
});

test("the found payments are saved as a file", async ({ page }) => {
  await button(page, "More").click();
  await page.getByRole("menuitem", { name: "Save as CSV…" }).click();
  await expect(toast(page)).toContainText("Saved 58 payments as payments.csv");
});

test("recent changes are listed and taken back, also together with later ones", async ({ page }) => {
  const pick = (name: string) => page.getByRole("combobox", { name: "Category of CORNER KIOSK 77" }).selectOption(name);
  await pick("Fun");
  await expect(toast(page)).toContainText("to Fun");
  await pick("Gifts");
  await expect(toast(page)).toContainText("to Gifts");
  await button(page, "More").click();
  await page.getByRole("menuitem", { name: "Recent changes" }).click();
  const sheet = page.getByRole("dialog", { name: "Recent changes" });
  await expect(sheet.getByRole("listitem")).toHaveCount(2);
  await sheet.getByRole("button", { name: /^Undo/ }).last().click();
  const question = page.getByRole("dialog", { name: "Undo the later changes too?" });
  await button(question, "Undo all 2 changes").click();
  await expect(sheet).toContainText("Nothing was changed yet.");
  await button(sheet, "Close").click();
  await expect(page.getByRole("combobox", { name: "Category of CORNER KIOSK 77" })).toHaveValue("");
});

/** The mock then has `count` payments, SHOP 0 first. Returns what was asked for. */
async function many(page: Page, count: number) {
  await go(page, { kind: "budgets" });
  await expect(title(page)).toHaveText("Budgets");
  const asked = await page.evaluateHandle(async (count) => {
    const w = window as any;
    const real = w.app.commands.finance_query;
    const one = (await real({ name: "transactions", args: { filter: {}, offset: 0, limit: 1 } })).rows[0];
    w.__all = Array.from({ length: count }, (_, i) => ({ ...one, id: 50_000 + i, name: `SHOP ${i}`, date: `2026-${`${12 - Math.floor((i * 10) / count)}`.padStart(2, "0")}-15` }));
    const asked: { offset: number; limit: number }[] = [];
    w.app.commands.finance_query = async (a: any) => {
      const answer = await real(a);
      if (a.name !== "transactions") return answer;
      asked.push(a.args);
      const all = w.__all.filter((r: any) => !a.args.filter.text || r.name.includes(a.args.filter.text));
      return { ...answer, rows: all.slice(a.args.offset, a.args.offset + a.args.limit), total: all.length };
    };
    return asked;
  }, count);
  await go(page, { kind: "transactions" });
  await expect(page.getByText(`${count.toLocaleString("en-US")} payments`, { exact: true })).toBeVisible();
  return asked;
}
const pages = (page: Page) => page.getByRole("group", { name: "Pages" });
const shops = (page: Page) => page.getByRole("checkbox", { name: /^Select SHOP/ });
/** The part of the page that scrolls. */
const box = (page: Page) => page.locator("[data-fill]");

test("20,000 payments: 100 on a page, and still quick", async ({ page }) => {
  const asked = await many(page, 20_000);
  expect(await asked.evaluate((a) => a[0])).toMatchObject({ offset: 0, limit: 100 });
  await expect(shops(page)).toHaveCount(100);
  // Scrolling brings no more.
  await box(page).evaluate((el) => (el.scrollTop = el.scrollHeight));
  await expect(row(page, "SHOP 99")).toBeInViewport();
  await expect(shops(page)).toHaveCount(100);
  await expect(pages(page)).toContainText("1–100 of 20,000");
  await pages(page).getByRole("combobox").selectOption({ label: "Page 200 of 200" });
  await expect(pages(page)).toContainText("19,901–20,000 of 20,000");
  await expect(row(page, "SHOP 19999")).toBeAttached();
  const took = await page.evaluate(async () => {
    const box = document.querySelectorAll<HTMLInputElement>("table input[type=checkbox]")[5];
    const from = performance.now();
    box.click();
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    return performance.now() - from;
  });
  expect(took).toBeLessThan(500);
});

test("only the rows scroll: column names, totals and pages stay, in every window", async ({ page }) => {
  await many(page, 250);
  for (const [width, height] of [[1440, 900], [1200, 780], [900, 600]]) {
    await page.setViewportSize({ width, height });
    await box(page).evaluate((el) => {
      (document.activeElement as HTMLElement).blur();
      el.scrollTop = el.scrollHeight;
    });
    await expect(row(page, "SHOP 99")).toBeInViewport({ ratio: 0.9 });
    expect(await page.getByRole("main").evaluate((el) => el.scrollHeight - el.clientHeight)).toBe(0);
    for (const one of [title(page), page.getByRole("searchbox"), page.getByText("250 payments", { exact: true }), page.getByRole("columnheader", { name: "Name" }), page.getByRole("columnheader", { name: "Amount" }), button(pages(page), "Next")])
      await expect(one, `${width}`).toBeInViewport({ ratio: 1 });
    // The day too, and a focused payment isn't under it.
    const date = page.getByRole("rowheader").last();
    await expect(date).toBeInViewport({ ratio: 1 });
    await shops(page).nth(80).focus();
    expect((await shops(page).nth(80).boundingBox())!.y).toBeGreaterThan((await date.boundingBox())!.y + 20);
    // Not under the rows.
    const head = page.getByRole("columnheader", { name: "Name" });
    expect(await head.evaluate((el) => { const r = el.getBoundingClientRect(); return el.contains(document.elementFromPoint(r.x + 5, r.y + r.height / 2)); })).toBe(true);
  }
});

test("pages: from the top, to the end and back, and another filter begins at 1", async ({ page }) => {
  await many(page, 250);
  await expect(button(pages(page), "Previous")).toBeDisabled();
  await box(page).evaluate((el) => (el.scrollTop = 900));
  await button(pages(page), "Next").click();
  await expect(pages(page)).toContainText("101–200 of 250");
  await expect(row(page, "SHOP 100")).toBeInViewport();
  expect(await box(page).evaluate((el) => el.scrollTop)).toBe(0);
  // The last one has no "Next": the focus isn't lost.
  await button(pages(page), "Next").focus();
  await page.keyboard.press("Enter");
  await expect(pages(page)).toContainText("201–250 of 250");
  await expect(button(pages(page), "Next")).toBeDisabled();
  await expect(box(page)).toBeFocused();
  // Another page and back: the same page and place.
  await box(page).evaluate((el) => (el.scrollTop = 300));
  await go(page, { kind: "budgets" });
  await expect(title(page)).toHaveText("Budgets");
  await expect(pages(page)).toHaveCount(0);
  await page.keyboard.press("ControlOrMeta+[");
  await expect(pages(page)).toContainText("201–250 of 250");
  await expect.poll(() => box(page).evaluate((el) => el.scrollTop)).toBe(300);
  // Fewer payments than before: the last page that is left.
  await page.evaluate(async () => {
    const w = window as any;
    w.__all.length = 120;
  });
  await row(page, "SHOP 200").getByRole("combobox").selectOption("Groceries");
  await expect(pages(page)).toContainText("101–120 of 120");
  await page.getByRole("searchbox").fill("SHOP");
  await expect(pages(page)).toContainText("1–100 of 120");
  await page.getByRole("searchbox").fill("SHOP 11");
  await expect(page.getByText("11 payments", { exact: true })).toBeVisible();
  await expect(pages(page)).toHaveCount(0);
});

test("after paging the focus is on nothing unseen, and Enter opens nothing", async ({ page }) => {
  await many(page, 250);
  await button(page, "SHOP 90").click();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await button(pages(page), "Next").click();
  await expect(pages(page)).toContainText("101–200");
  await button(pages(page), "Next").focus();
  await page.keyboard.press("Enter");
  await expect(pages(page)).toContainText("201–250");
  await expect(box(page)).toBeFocused();
  await page.keyboard.press("Enter");
  await page.waitForTimeout(200);
  await expect(page.getByRole("dialog")).toHaveCount(0);
});

test("the focus goes on to the list, also before the browser has let go of the disabled button", async ({ page }) => {
  await many(page, 250);
  await button(pages(page), "Next").click();
  await expect(pages(page)).toContainText("101–200");
  // As on a busy computer: the list looks for the focus before the window is drawn again. Until then
  // the focus stays on the button that just became disabled.
  await page.evaluate(() => {
    const real = window.setTimeout.bind(window);
    window.setTimeout = ((run: () => void, ms?: number) => (ms === 50 ? (queueMicrotask(run), 0) : real(run, ms))) as typeof setTimeout;
  });
  await button(pages(page), "Next").focus();
  await page.keyboard.press("Enter");
  await expect(pages(page)).toContainText("201–250");
  await expect(box(page)).toBeFocused();
});

test("an error on the next page keeps this one, and Try again goes on", async ({ page }) => {
  await many(page, 250);
  await page.evaluate(() => {
    const w = window as any;
    const real = w.app.commands.finance_query;
    w.__fail = true;
    w.app.commands.finance_query = async (a: any) => {
      if (w.__fail && a.name === "transactions" && a.args.offset === 100) throw "the disk is slow";
      return real(a);
    };
  });
  await button(pages(page), "Next").click();
  await expect(page.getByRole("main")).toContainText("disk is slow");
  await expect(row(page, "SHOP 5").first()).toBeVisible();
  await expect(pages(page)).toContainText("1–100 of 250");
  await page.evaluate(() => ((window as any).__fail = false));
  await button(page, "Try again").click();
  await expect(pages(page)).toContainText("101–200 of 250");
});

test("quick clicks on Next all count, and a low window doesn't jump up", async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 600 });
  await many(page, 500);
  await button(page, "Filter").click();
  const main = page.getByRole("main");
  await main.evaluate((el) => (el.scrollTop = el.scrollHeight));
  const top = await main.evaluate((el) => el.scrollTop);
  expect(top).toBeGreaterThan(20);
  await page.evaluate(() => {
    const w = window as any;
    const real = w.app.commands.finance_query;
    w.app.commands.finance_query = async (a: any) => (await new Promise((r) => setTimeout(r, a.name === "transactions" ? 300 : 0)), real(a));
  });
  for (let i = 0; i < 3; i++) await button(pages(page), "Next").click();
  await expect(pages(page)).toContainText("301–400 of 500");
  expect(await main.evaluate((el) => el.scrollTop)).toBe(top);
  await page.getByRole("searchbox").fill("SHOP");
  await expect.poll(() => main.evaluate((el) => el.scrollTop)).toBe(0);
});

test("a payment that moves far down doesn't take the focus out of view", async ({ page }) => {
  await many(page, 90);
  await page.evaluate(() => {
    const w = window as any;
    const real = w.app.commands.finance_action;
    w.app.commands.finance_action = async (a: any) => {
      // The focus is lost while the change is saved: what gives it back comes after.
      (document.activeElement as HTMLElement).blur();
      const moved = w.__all.splice(2, 1)[0];
      w.__all.push({ ...moved, date: "2026-01-01" });
      return real(a);
    };
  });
  await row(page, "SHOP 2").first().getByRole("combobox").selectOption("Groceries");
  await expect(page.getByRole("rowheader").last()).toContainText("1 Jan 2026");
  await expect(page.locator("[data-fill] :focus, [data-fill]:focus")).toHaveCount(1);
  await expect(page.locator("[data-fill] :focus, [data-fill]:focus")).toBeInViewport();
});

test("a selection goes over several pages", async ({ page }) => {
  await many(page, 250);
  const all = page.getByRole("checkbox", { name: "Select all shown" });
  await shops(page).nth(2).check();
  await button(pages(page), "Next").click();
  await expect(row(page, "SHOP 100")).toBeVisible();
  await expect(page.getByText("1 selected")).toBeVisible();
  await all.check();
  await expect(page.getByText("101 selected")).toBeVisible();
  await all.uncheck();
  await expect(page.getByText("1 selected")).toBeVisible();
  await button(page, "Select all 250 found").click();
  await expect(page.getByText("250 selected")).toBeVisible();
  await button(pages(page), "Previous").click();
  await expect(shops(page).nth(2)).toBeChecked();
});

test("a selection ends with another filter, also if it is answered late", async ({ page }) => {
  const search = page.getByRole("searchbox");
  await page.getByRole("checkbox", { name: /^Select HARBOR DENTAL/ }).check();
  await expect(page.getByText("1 selected")).toBeVisible();
  await search.fill("green");
  await expect(page.getByText("9 payments", { exact: true })).toBeVisible();
  await expect(page.getByText(/selected/)).toHaveCount(0);

  await search.fill("");
  await page.getByRole("checkbox", { name: /^Select HARBOR DENTAL/ }).check();
  // Only the answer with all payments waits.
  await answer(page, "finance_query", (a, q) => (q.args.limit === 58 ? new Promise((done) => ((window as any).__late = () => done(a))) : a));
  await button(page, "Select all 58 found").click();
  await page.waitForFunction(() => (window as any).__late);
  await search.fill("green");
  await expect(page.getByText("9 payments", { exact: true })).toBeVisible();
  await page.evaluate(() => (window as any).__late());
  await page.waitForTimeout(100);
  await expect(page.getByText(/selected/)).toHaveCount(0);
});

test("a payment that leaves the list leaves the selection", async ({ page }) => {
  await page.getByRole("searchbox").fill("green");
  await expect(page.getByText("9 payments", { exact: true })).toBeVisible();
  await page.getByRole("checkbox", { name: "Select all shown" }).check();
  await expect(page.getByText("9 selected")).toBeVisible();
  await page.evaluate(async () => {
    const { ipc } = (window as any).app;
    const { rows } = await ipc.financeQuery("transactions", { filter: { text: "green" }, offset: 0, limit: 1 });
    await ipc.financeAction("update_transaction", { id: rows[0].id, set: { name: "Another shop" } });
  });
  await expect(page.getByText("8 selected")).toBeVisible();
  await button(page, "Delete").click();
  await expect(toast(page)).toContainText("Deleted 8 payments");
});

test("while other filters load, the old rows can't be selected; after an error they are gone", async ({ page }) => {
  await answer(page, "finance_query", (a, q) => (q.args.filter?.text === "green" ? new Promise((_, fail) => ((window as any).__fail = () => fail("The disk is full."))) : a));
  await page.getByRole("searchbox").fill("green");
  await expect(page.getByRole("checkbox", { name: "Select all shown" })).toBeDisabled();
  await expect(page.getByRole("checkbox", { name: /^Select HARBOR DENTAL/ })).toBeDisabled();
  await page.waitForFunction(() => (window as any).__fail);
  await page.evaluate(() => (window as any).__fail());
  await expect(page.getByRole("alert")).toContainText("The disk is full.");
  await expect(page.getByRole("table", { name: "Payments" })).toHaveCount(0);
  await expect(page.getByText("58 payments")).toHaveCount(0);
});

test("a category for more than 20 asks first", async ({ page }) => {
  await page.getByRole("checkbox", { name: "Select all shown" }).check();
  const category = page.getByRole("combobox", { name: "Category for the selected payments" });
  await category.selectOption("Fun");
  const question = page.getByRole("dialog", { name: "Move 58 payments to Fun?" });
  await button(question, "Cancel").click();
  await closed(question);
  await expect(page.getByText("58 selected")).toBeVisible();
  await expect(toast(page)).toHaveCount(0);
  await expect(page.getByRole("combobox", { name: "Category of CORNER KIOSK 77" })).toHaveValue("");
  await category.selectOption("Fun");
  await button(question, "Change 58 payments").click();
  await expect(page.getByRole("combobox", { name: "Category of CORNER KIOSK 77" })).toHaveValue("Fun");
});

test("a change that fails says why, and one that changes nothing says so", async ({ page }) => {
  const category = page.getByRole("combobox", { name: "Category of CORNER KIOSK 77" });
  await answer(page, "finance_action", () => {
    throw "The disk is full.";
  });
  await category.selectOption("Fun");
  await expect(toast(page)).toContainText("The disk is full.");
  await expect(category).toHaveValue("");
  await answer(page, "finance_action", (a) => ({ ...a, change: null }));
  await category.selectOption("Fun");
  await expect(toast(page)).toContainText("Nothing changed. It was like this already.");
});

test("one side of a transfer: the question says how many payments go", async ({ page }) => {
  await page.getByRole("checkbox", { name: /^Select CORNER KIOSK 77/ }).check();
  await page.getByRole("checkbox", { name: /^Select To savings/ }).first().check();
  await button(page, "Delete").click();
  const question = page.getByRole("dialog", { name: "Delete 3 payments?" });
  await expect(question).toContainText("One of them is the other side of a transfer.");
  await button(question, "Delete 3 payments").click();
  await expect(toast(page)).toContainText("Deleted 3 payments");
  await expect(page.getByText("55 payments", { exact: true })).toBeVisible();
});

test("a day counts only when it is whole", async ({ page }) => {
  await button(page, "Filter").click();
  const from = page.getByRole("group", { name: "Filter" }).getByLabel("From");
  for (const typed of ["0002-12-15", "0202-12-15"]) await from.fill(typed);
  await expect(page.getByRole("list", { name: chips })).toHaveCount(0);
  await from.fill("2026-12-15");
  await expect(page.getByRole("list", { name: chips })).toContainText("from 15 Dec 2026");
});

test("two filters with the same words don't break the page", async ({ page }) => {
  await page.evaluate(() => (window as any).app.ipc.financeAction("save_category", { name: "Spending", type: "expense" }));
  await go(page, { kind: "transactions", filter: { counts: "spending", categories: ["Spending"] } });
  await expect(button(page, "Remove filter: Spending")).toHaveCount(2);
  await button(page, "Remove filter: Spending").first().click();
  await expect(button(page, "Remove filter: Spending")).toHaveCount(1);
});
