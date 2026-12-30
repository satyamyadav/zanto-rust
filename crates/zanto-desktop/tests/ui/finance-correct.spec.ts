import { test, expect, type Page } from "@playwright/test";
import { answer, bar, button, choose, file, go, start, tab, title, toast } from "./finance";

// The mock holds the payments of testdata/edge/balance-does-not-add-up.csv.
const NAME = "balance-does-not-add-up.csv";
const STOPS = "The balance stops adding up at FIZZWOCK CAFE, 17 Nov 2026.";
const card = (page: Page) => file(page, NAME);
const correctIt = (page: Page, name = NAME) => button(file(page, name), "Correct it");

async function account(page: Page, name = NAME) {
  await file(page, name).getByRole("combobox", { name: "Which account is this from?" }).selectOption({ label: "Everyday (USD)" });
  await button(file(page, name), "Continue").click();
}
const statements = (page: Page) =>
  page.evaluate(async () => (await (window as any).app.commands.finance_query({ name: "statements", args: {} })).statements.length as number);

async function fix(page: Page) {
  await expect(title(page)).toHaveText(NAME);
  await expect(title(page)).toBeFocused();
  const marked = page.locator("tr[aria-current]");
  await expect(marked).toContainText("FIZZWOCK CAFE");
  await marked.getByRole("button").click();
  await page.getByRole("menuitem", { name: "Correct this payment…" }).click();
  const sheet = page.getByRole("dialog", { name: "Correct a payment" });
  await expect(sheet.getByLabel("Amount (USD)")).toHaveValue("7.85");
  await sheet.getByLabel("Amount (USD)").fill("8.75");
  await button(sheet, "Save").click();
  await expect(page.getByText("Now it adds up.")).toBeVisible();
}

test.describe("with accounts", () => {
  test.beforeEach(async ({ page }) => {
    await start(page);
    await go(page, { kind: "import" });
    await expect(title(page)).toHaveText("Import");
  });

  test("the card names the payment, and 'Correct it' leads to the correction and back", async ({ page }) => {
    await choose(page, NAME);
    // Not while the account is open.
    await expect(correctIt(page)).toHaveCount(0);
    await account(page);
    await expect(card(page)).toContainText(`${STOPS} Until it is corrected, nothing of this file counts.`);
    await expect(bar(page)).toContainText("1 file to import, its balance doesn't add up.");
    await correctIt(page).focus();
    await page.keyboard.press("Enter");
    await fix(page);
    await button(page, "Add files").click();
    await expect(title(page)).toHaveText("Import");
    await expect(button(card(page), "Check it")).toBeVisible();
    await button(card(page), "Check it").click();
    await page.keyboard.press("ControlOrMeta+[");
    await expect(title(page)).toHaveText("Import");
    await correctIt(page).waitFor({ state: "detached" });
  });

  test("adding it goes back to the files", async ({ page }) => {
    await choose(page, NAME);
    await account(page);
    await correctIt(page).click();
    await fix(page);
    await button(page, "Add to my payments").click();
    await expect(title(page)).toHaveText("Import");
    await expect(tab(page, "Add files")).toHaveAttribute("aria-current", "true");
    await expect(title(page)).toBeFocused();
    await expect(card(page)).toContainText("Balance checked");
    await expect(page.getByText("Nothing is counted yet.")).toHaveCount(0);
  });

  test("the other files stay as they are", async ({ page }) => {
    await choose(page, "june.pdf", NAME, "unclear.csv");
    await account(page, "june.pdf");
    await expect(bar(page)).toContainText("2 files to import, 1 doesn't add up,");
    await correctIt(page).click();
    await expect(page.getByText("2 files are waiting to be imported.")).toBeVisible();
    await fix(page);
    await button(page, "Add files").click();
    await expect(file(page, "june.pdf")).toContainText("Balance checked");
    await expect(file(page, "unclear.csv")).toContainText("A question for you");
    await expect(bar(page)).toContainText("1 file ready,");
    expect(await statements(page)).toBeGreaterThan(0);
    await button(bar(page), "Import").click();
    await expect(file(page, "june.pdf")).toContainText("3 added");
  });

  test("'Import' at the bottom takes all files, also this one", async ({ page }) => {
    await choose(page, "june.pdf", NAME);
    await account(page, "june.pdf");
    await button(bar(page), "Import 2 files").click();
    await expect(file(page, "june.pdf")).toContainText("3 added");
    await expect(card(page)).toContainText("nothing is counted until you have looked at it");
  });

  test("two files that don't add up", async ({ page }) => {
    await choose(page, NAME, "broken.csv");
    await account(page);
    await expect(bar(page)).toContainText("2 files to import, their balances don't add up.");
  });

  test("also while the reading is changed, since a column can be the cause", async ({ page }) => {
    await choose(page, NAME);
    await account(page);
    await button(card(page), "Change…").click();
    await expect(card(page)).toContainText(`${STOPS} A wrong column can cause this too.`);
    await correctIt(page).click();
    await fix(page);
  });

  test("a double click imports once", async ({ page }) => {
    await choose(page, NAME);
    await account(page);
    const before = await statements(page);
    await page.evaluate(() => {
      const w = window as any;
      const real = w.app.commands.import_statement;
      w.__calls = 0;
      w.app.commands.import_statement = async (a: unknown) => {
        w.__calls++;
        await new Promise((r) => (w.__go = r));
        return real(a);
      };
    });
    await correctIt(page).dblclick();
    await expect(correctIt(page)).toBeDisabled();
    await page.evaluate(() => (window as any).__go());
    await expect(title(page)).toHaveText(NAME);
    expect(await page.evaluate(() => (window as any).__calls)).toBe(1);
    expect(await statements(page)).toBe(before + 1);
  });

  test("a failed import is said in the card", async ({ page }) => {
    await choose(page, NAME);
    await account(page);
    await answer(page, "import_statement", () => {
      throw "the disk is full";
    });
    await correctIt(page).click();
    await expect(card(page).getByRole("alert")).toContainText("The disk is full.");
    await expect(button(card(page), "Try again")).toBeFocused();
    await expect(title(page)).toHaveText("Import");
  });

  test("the last balance, or a payment without a direction, has its own words", async ({ page }) => {
    await choose(page, "nodirection.csv");
    await account(page, "nodirection.csv");
    await expect(file(page, "nodirection.csv")).toContainText("HARBOR DENTAL, 19 Dec 2026 doesn't say if money came in or went out.");
    await answer(page, "preview_statement", (a: any) => ({ ...a, result: a.result && { ...a.result, break: { ...a.result.break, row: null } } }));
    await choose(page, "broken.csv");
    await account(page, "broken.csv");
    await expect(file(page, "broken.csv")).toContainText("The last balance doesn't fit. A payment may be missing or wrong.");
    await expect(correctIt(page, "broken.csv")).toBeVisible();
  });

  test("a scan keeps its own way", async ({ page }) => {
    await choose(page, "photographed-broken.pdf");
    await account(page, "photographed-broken.pdf");
    await expect(file(page, "photographed-broken.pdf")).toContainText("This is a scan.");
    await expect(correctIt(page, "photographed-broken.pdf")).toHaveCount(0);
    await expect(bar(page)).toContainText("1 file ready.");
  });
});

const undoIt = (page: Page) => button(toast(page), "Undo").click();
/** An import is only taken back after a question. */
async function undoImport(page: Page) {
  await undoIt(page);
  await button(page.getByRole("dialog"), "Undo").click();
}
/** Back at the card, which can be imported again. */
async function takenBack(page: Page, where: string) {
  await expect(title(page)).toHaveText(where);
  await expect(title(page)).toBeFocused();
  await expect(page.getByText(/There is no statement/)).toHaveCount(0);
  await expect(toast(page)).toContainText("Undone");
  await expect(correctIt(page)).toBeEnabled();
  expect(await statements(page)).toBe(0);
}

for (const [way, openIt] of [
  ["'Correct it'", (page: Page) => correctIt(page).click()],
  [
    "'Import' and 'Check it'",
    async (page: Page) => {
      await button(bar(page), "Import").click();
      await button(card(page), "Check it").click();
    },
  ],
] as const) {
  test(`Undo after ${way} goes back to the files, and the file can be imported again`, async ({ page }) => {
    await start(page, { __mockEmpty: true });
    await page.evaluate(() => (window as any).app.commands.finance_action({ name: "save_account", args: { name: "Everyday", type: "checking", currency: "USD" } }));
    await go(page, { kind: "import" });
    await choose(page, NAME);
    await openIt(page);
    await expect(title(page)).toHaveText(NAME);
    // Declined: nothing happens.
    await undoIt(page);
    await button(page.getByRole("dialog"), "Cancel").click();
    await expect(title(page)).toHaveText(NAME);
    await expect(page.locator("tr[aria-current]")).toContainText("FIZZWOCK CAFE");
    await undoImport(page);
    await takenBack(page, "Import");
    await expect(bar(page)).toContainText("1 file to import");
    await correctIt(page).click();
    await fix(page);
    await button(page, "Add to my payments").click();
    await expect(card(page)).toContainText("Balance checked");
  });

  test(`at first start, Undo after ${way} goes back there`, async ({ page }) => {
    await start(page, { __mockEmpty: true });
    await go(page, { kind: "first_start" });
    await page.getByRole("combobox", { name: "Currency" }).selectOption("USD");
    await button(page, "Continue").click();
    await page.getByRole("textbox", { name: "Name" }).fill("Everyday");
    await button(page, "Continue").click();
    await choose(page, NAME);
    await openIt(page);
    await expect(title(page)).toHaveText(NAME);
    await undoImport(page);
    await takenBack(page, "Welcome to zanto");
    await correctIt(page).click();
    await fix(page);
  });
}

test("not while other files are still being read", async ({ page }) => {
  await start(page);
  await go(page, { kind: "import" });
  await choose(page, NAME);
  await account(page);
  await page.evaluate(() => {
    const w = window as any;
    const real = w.app.commands.preview_statement;
    w.app.commands.preview_statement = async (a: unknown) => {
      await new Promise((r) => (w.__go = r));
      return real(a);
    };
  });
  await choose(page, "june.pdf");
  await expect(correctIt(page)).toBeDisabled();
  await page.evaluate(() => (window as any).__go());
  await expect(correctIt(page)).toBeEnabled();
});

test("at first start it works, and leads back there", async ({ page }) => {
  await start(page, { __mockEmpty: true });
  await go(page, { kind: "first_start" });
  await page.getByRole("combobox", { name: "Currency" }).selectOption("USD");
  await button(page, "Continue").click();
  await page.getByRole("textbox", { name: "Name" }).fill("Everyday");
  await button(page, "Continue").click();
  await expect(page.getByRole("heading", { name: "The statements of Everyday" })).toBeVisible();
  await choose(page, NAME);
  await expect(card(page)).toContainText(STOPS);
  await correctIt(page).click();
  await fix(page);
  await button(page, "Welcome").click();
  await expect(title(page)).toHaveText("Welcome to zanto");
  await button(card(page), "Check it").click();
  await button(page, "Add to my payments").click();
  await expect(title(page)).toHaveText("Welcome to zanto");
  await expect(card(page)).toContainText("Balance checked");
  await button(bar(page), "Continue").click();
  await expect(page.getByText(/^4 payments from/)).toBeVisible();
});
