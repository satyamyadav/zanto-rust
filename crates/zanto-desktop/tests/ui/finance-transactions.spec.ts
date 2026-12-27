import { test, expect } from "@playwright/test";
import { button, go, row, start, title, toast } from "./finance";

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
  await expect(button(page, "HARBOR DENTAL")).toBeFocused();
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
    const { ipc } = await import(/* @vite-ignore */ "/src/lib/ipc.ts" as string);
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

test("20,000 payments: 100 at a time, and still quick", async ({ page }) => {
  await go(page, { kind: "budgets" });
  await expect(title(page)).toHaveText("Budgets");
  const sizes = await page.evaluateHandle(async () => {
    const { commands } = await import(/* @vite-ignore */ "/src/lib/mock/core.ts" as string);
    const real = commands.finance_query;
    const one = (await real({ name: "transactions", args: { filter: {}, offset: 0, limit: 1 } })).rows[0];
    const all = Array.from({ length: 20_000 }, (_, i) => ({ ...one, id: 50_000 + i, name: `SHOP ${i}`, date: `2026-${`${12 - Math.floor(i / 2000)}`.padStart(2, "0")}-15` }));
    const sizes: number[] = [];
    commands.finance_query = async (a: any) => {
      const answer = await real(a);
      if (a.name !== "transactions") return answer;
      sizes.push(a.args.limit);
      return { ...answer, rows: all.slice(a.args.offset, a.args.offset + a.args.limit), total: all.length };
    };
    return sizes;
  });
  await go(page, { kind: "transactions" });
  await expect(page.getByText("20,000 payments", { exact: true })).toBeVisible();
  await expect(row(page, /^SHOP|SHOP 0/).first()).toBeVisible();
  expect(await sizes.evaluate((s) => s[0])).toBe(100);
  const list = page.getByRole("checkbox", { name: /^Select SHOP/ });
  expect(await list.count()).toBeLessThanOrEqual(200);
  // Scrolling brings the next ones, without losing the place.
  for (const more of [200, 300, 400]) {
    await page.locator("main").evaluate((el) => (el.scrollTop = el.scrollHeight));
    await expect.poll(() => list.count()).toBeGreaterThanOrEqual(more);
  }
  // 500 rows are there: a choice in the list must still feel direct.
  const took = await page.evaluate(async () => {
    const box = document.querySelectorAll<HTMLInputElement>("table input[type=checkbox]")[5];
    const from = performance.now();
    box.click();
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    return performance.now() - from;
  });
  expect(took).toBeLessThan(500);
});
