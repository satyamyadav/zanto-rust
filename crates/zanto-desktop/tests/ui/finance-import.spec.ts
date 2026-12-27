import { test, expect, type Page } from "@playwright/test";
import { closed } from "./app";
import { button, choose, drop, file, go, row, start, title, toast } from "./finance";

const importButton = (page: Page) => page.getByRole("main").getByRole("button", { name: /^Import( \d+ files)?$/ });
const pickAccount = async (page: Page, name: string, account = "Everyday (USD)") => {
  await file(page, name).getByRole("combobox", { name: "Which account is this from?" }).selectOption({ label: account });
  await button(file(page, name), "Continue").click();
};

test.describe("with accounts", () => {
  test.beforeEach(async ({ page }) => {
    await start(page);
    await go(page, { kind: "import" });
    await expect(title(page)).toHaveText("Import");
  });

  test("several files at once: one answer for all, and each gets its own result", async ({ page }) => {
    await choose(page, "june.pdf", "scan.pdf", "nobalance.csv", "broken.csv");
    await expect(file(page, "scan.pdf").getByRole("alert")).toHaveText("This PDF is a scan. zanto can't read it safely yet.");
    await expect(page.getByLabel("Also for 2 other files")).toHaveCount(3);
    await pickAccount(page, "june.pdf");
    await expect(file(page, "june.pdf")).toContainText("Balance checked");
    await expect(file(page, "nobalance.csv")).toContainText("Not checked");
    await expect(file(page, "broken.csv")).toContainText("Doesn't add up");
    await expect(importButton(page)).toHaveText("Import 3 files");
    await importButton(page).click();
    await expect(file(page, "june.pdf")).toContainText("3 added");
    await expect(file(page, "nobalance.csv")).toContainText("3 already there");
    await expect(file(page, "broken.csv")).toContainText("nothing is counted until you have looked at it");
    await expect(importButton(page)).toHaveCount(0);
  });

  test("one account for one file only", async ({ page }) => {
    await choose(page, "june.pdf", "pending.csv");
    await file(page, "june.pdf").getByLabel("Also for 1 other file").uncheck();
    await pickAccount(page, "june.pdf");
    await expect(file(page, "june.pdf")).toContainText("Balance checked");
    await expect(file(page, "pending.csv")).toContainText("A question for you");
    await pickAccount(page, "pending.csv", "Blue card (USD)");
    await expect(file(page, "pending.csv")).toContainText("Blue card");
    await expect(file(page, "pending.csv")).toContainText("3 pending payments left out.");
  });

  test("a file chosen again is read again and says that it is there", async ({ page }) => {
    await choose(page, "june.pdf");
    await choose(page, "june.pdf");
    await expect(toast(page)).toContainText("This file is in the list already.");
    await expect(page.getByRole("region", { name: "june.pdf" })).toHaveCount(1);
    await pickAccount(page, "june.pdf");
    await importButton(page).click();
    await expect(file(page, "june.pdf")).toContainText("3 added");
    await choose(page, "june.pdf");
    await expect(page.getByRole("region", { name: "june.pdf" })).toHaveCount(1);
    await expect(file(page, "june.pdf")).toContainText(/already/);
    await expect(importButton(page)).toHaveCount(0);
  });

  test("a password is asked for, a wrong one can be corrected, and it isn't kept", async ({ page }) => {
    await choose(page, "locked.pdf");
    const locked = file(page, "locked.pdf");
    await locked.getByLabel("Password of the file").fill("nope");
    await button(locked, "Open").click();
    await expect(locked.getByRole("alert")).toContainText(/wrong|not correct|not the/i);
    // Leaving the page forgets it.
    await go(page, { kind: "accounts" });
    await expect(title(page)).toHaveText("Accounts");
    await go(page, { kind: "import" });
    await expect(locked.getByLabel("Password of the file")).toHaveValue("");
    await locked.getByLabel("Password of the file").fill("secret");
    await page.keyboard.press("Enter");
    await expect(locked).toContainText("A question for you");
  });

  test("what is unclear is asked, not guessed", async ({ page }) => {
    await choose(page, "unclear.csv");
    const unclear = file(page, "unclear.csv");
    await unclear.getByRole("combobox", { name: "Which account is this from?" }).selectOption({ label: "Everyday (USD)" });
    await expect(button(unclear, "Continue")).toBeDisabled();
    await unclear.getByLabel("The day: 1 December").check();
    await button(unclear, "Continue").click();
    await expect(unclear).toContainText("How zanto read this: Day first");
    // And can be changed afterwards.
    await button(unclear, "Change…").click();
    await expect(unclear.getByRole("combobox", { name: "What is in the column Amount?" })).toHaveValue("amount");
    await unclear.getByRole("combobox", { name: "What is in the column Date?" }).selectOption("");
    await expect(button(unclear, "Read it like this")).toBeDisabled();
  });

  test("a question names a line of the file", async ({ page }) => {
    await choose(page, "unsigned.csv", "thousands.csv", "refunded.csv");
    await file(page, "unsigned.csv").getByRole("combobox", { name: "Which account is this from?" }).selectOption({ label: "Everyday (USD)" });
    const unsigned = file(page, "unsigned.csv").getByRole("group", { name: "GREEN BASKET 1812 31.20: did you spend this or receive it?" });
    await unsigned.getByLabel("I spent it").check();
    await button(file(page, "unsigned.csv"), "Continue").click();
    await expect(file(page, "unsigned.csv")).toContainText("no sign = money out");

    const amounts = file(page, "thousands.csv").getByRole("group", { name: "Is 640.000 six hundred and forty, or six hundred and forty thousand?" });
    await amounts.getByLabel("Six hundred and forty thousand").check();
    await button(file(page, "thousands.csv"), "Continue").click();
    await expect(file(page, "thousands.csv")).toContainText("amounts like 1.234,50");

    const refunded = file(page, "refunded.csv");
    await expect(refunded).toContainText("LAMP SHOP");
    await expect(button(refunded, "Continue")).toBeDisabled();
    await refunded.getByLabel("No, leave it out").check();
    await button(refunded, "Continue").click();
    await expect(refunded).toContainText("See all 3 payments");
  });

  test("what zanto noticed in a file is said", async ({ page }) => {
    await choose(page, "twin-zero-nobalance.csv");
    const twin = file(page, "twin-zero-nobalance.csv");
    await pickAccount(page, "twin-zero-nobalance.csv");
    await expect(twin).toContainText("1 line without an amount left out: line 5.");
    await expect(twin).toContainText("zanto didn't find both the start and the end balance.");
    await importButton(page).click();
    await expect(twin).toContainText("the same payments as in june.pdf");
  });

  test("typed balances check a file that has none", async ({ page }) => {
    await choose(page, "nobalance.csv");
    await pickAccount(page, "nobalance.csv");
    const none = file(page, "nobalance.csv");
    await expect(none).toContainText("Not checked");
    await none.getByLabel("Start balance").fill("1000");
    await none.getByLabel("End balance").fill("903.80");
    await button(none, "Check").click();
    await expect(none).toContainText("Balance checked");
  });

  test("files stay when the page is left in the middle of an import", async ({ page }) => {
    await choose(page, "june.pdf", "unclear.csv");
    await pickAccount(page, "june.pdf");
    await file(page, "unclear.csv").getByLabel("The month: 12 January").check();
    await go(page, { kind: "overview" });
    await expect(title(page)).toHaveText("Overview");
    await page.keyboard.press("ControlOrMeta+[");
    await expect(file(page, "june.pdf")).toContainText("Balance checked");
    await expect(file(page, "unclear.csv").getByLabel("The month: 12 January")).toBeChecked();
    // Also while a held statement is looked at.
    await go(page, { kind: "import", statementId: 11 });
    await expect(page.getByText("2 files are waiting to be imported.")).toBeVisible();
    await button(page, "Show").click();
    await importButton(page).click();
    await expect(file(page, "june.pdf")).toContainText("3 added");
  });

  test("dropped files are read like chosen ones: early, during an import, and beside a held statement", async ({ page }) => {
    await go(page, { kind: "overview" });
    await expect(title(page)).toHaveText("Overview");
    await page.evaluate(async () => {
      const { nav, emitDrop } = (window as any).app;
      nav.go({ kind: "import" });
      // The page is there, its accounts aren't.
      while (document.querySelector("h1")?.textContent !== "Import") await Promise.resolve();
      emitDrop({ type: "drop", paths: ["/files/june.pdf", "/files/scan.pdf"] });
    });
    await expect(file(page, "scan.pdf")).toContainText("This PDF is a scan.");
    await pickAccount(page, "june.pdf");
    // The import takes a moment: the next file comes meanwhile.
    await page.evaluate(async () => {
      const { commands } = (window as any).app;
      const real = commands.import_statement;
      commands.import_statement = async (a: unknown) => {
        await new Promise((r) => ((window as any).__go = r));
        return real(a);
      };
    });
    await importButton(page).click();
    await expect(button(page, "Importing…")).toBeDisabled();
    await drop(page, "pending.csv");
    await expect(file(page, "pending.csv")).toContainText("A question for you");
    await page.evaluate(() => (window as any).__go());
    await expect(file(page, "june.pdf")).toContainText("3 added");
    await expect(file(page, "pending.csv")).toContainText("A question for you");

    await go(page, { kind: "import", statementId: 11 });
    await expect(title(page)).toHaveText("everyday-august.csv");
    await drop(page, "overlap.csv");
    // With the scan, which is still in the list.
    await expect(page.getByText("3 files are waiting to be imported.")).toBeVisible();
    await expect(title(page)).toHaveText("everyday-august.csv");
  });

  test("a held statement stays out until it is corrected", async ({ page }) => {
    await choose(page, "broken.csv");
    await pickAccount(page, "broken.csv");
    await importButton(page).click();
    await button(file(page, "broken.csv"), "Check it").click();
    await expect(page.getByText("The balance stops adding up at one payment.")).toBeVisible();
    await expect(button(page, "Add to my payments")).toHaveCount(0);
    const marked = page.locator("tr[aria-current]");
    await expect(marked).toContainText("HARBOR DENTAL");
    await marked.getByRole("button").click();
    await page.getByRole("menuitem", { name: "Correct this payment…" }).click();
    const sheet = page.getByRole("dialog", { name: "Correct a payment" });
    await sheet.getByLabel("Amount (USD)").fill("60");
    await button(sheet, "Save").click();
    await expect(page.getByText("Now it adds up.")).toBeVisible();
    await expect(page.getByText(/In the file: .*50\.00/)).toBeVisible();
    // Still not counted.
    await go(page, { kind: "transactions", filter: { from: "2026-12-19", to: "2026-12-19" } });
    await expect(page.getByText("No payment fits these filters.")).toBeVisible();
    await page.keyboard.press("ControlOrMeta+[");
    await button(page, "Add to my payments").click();
    await expect(title(page)).toHaveText("Import");
    await expect(toast(page)).toContainText("3 payments added");
    await expect(file(page, "broken.csv")).toContainText("Balance checked");
  });

  test("a balance that doesn't add up is accepted only after a second question", async ({ page }) => {
    await button(page, "Check everyday-august.csv").click();
    await expect(title(page)).toHaveText("everyday-august.csv");
    await button(page, "Add anyway…").click();
    const question = page.getByRole("dialog", { name: "Add it although it doesn't add up?" });
    await button(question, "Cancel").click();
    await expect(title(page)).toHaveText("everyday-august.csv");
    await button(page, "Add anyway…").click();
    await button(question, "Add anyway").click();
    await expect(title(page)).toHaveText("Import");
    await expect(page.getByRole("listitem").filter({ hasText: "everyday-august.csv" })).toContainText("Accepted by you");
  });

  test("a pair counts twice until the user decides", async ({ page }) => {
    const pair = page.getByRole("group", { name: "Is this the same payment twice?" });
    await expect(pair).toContainText("GREEN BASKET 0612");
    await go(page, { kind: "transactions", filter: { text: "23.4" } });
    await expect(page.getByText("2 payments", { exact: true })).toBeVisible();
    await page.keyboard.press("ControlOrMeta+[");
    await button(pair, "Same, count it once").click();
    await expect(pair).toHaveCount(0);
    await go(page, { kind: "transactions", filter: { text: "23.4" } });
    await expect(page.getByText("1 payment", { exact: true })).toBeVisible();
    await page.keyboard.press("ControlOrMeta+[");
    await button(page.getByRole("group", { name: "Is this a transfer between your accounts?" }), "Yes, a transfer").click();
    await expect(page.getByRole("group", { name: /^Is this/ })).toHaveCount(0);
  });

  test("the second click of a double click answers no other pair; the focus goes on", async ({ page }) => {
    const pairs = page.getByRole("group", { name: /^Is this/ });
    const yes = button(pairs.first(), /^(Same, count it once|Yes, a transfer)$/);
    await expect(pairs).toHaveCount(2);
    const at = (await yes.boundingBox())!;
    const click = () => page.mouse.click(at.x + 20, at.y + at.height / 2);
    await click();
    await expect(pairs).toHaveCount(1);
    await click();
    await page.waitForTimeout(100);
    await expect(pairs).toHaveCount(1);
    await yes.focus();
    await page.keyboard.press("Enter");
    await expect(pairs).toHaveCount(0);
    await expect(page.getByRole("region", { name: "Needs you" }).locator(":focus")).toHaveCount(1);
  });

  test("the question before removing says how many the user had changed", async ({ page }) => {
    await page.evaluate(() => (window as any).app.ipc.financeAction("update_transaction", { id: 34, set: { note: "Mine" } }));
    await button(page, "More for everyday-november.pdf").click();
    await page.getByRole("menuitem", { name: "Remove statement…" }).click();
    const question = page.getByRole("dialog", { name: "Remove everyday-november.pdf?" });
    await expect(question).toContainText(/\d+ payments will go\. 1 of them was changed by you\./);
    await button(question, "Cancel").click();
    await closed(question);
    await expect(button(page, "More for everyday-november.pdf")).toBeVisible();
  });

  test("an import leads to its payments, and can be undone", async ({ page }) => {
    await choose(page, "june.pdf");
    await pickAccount(page, "june.pdf");
    await importButton(page).click();
    await button(file(page, "june.pdf"), "View payments").click();
    await expect(page.getByRole("list", { name: "Active filters" })).toContainText("june.pdf");
    await expect(page.getByText("3 payments", { exact: true })).toBeVisible();
    await button(page, "Clear all").click();
    await expect(row(page, "NORTHWIND PAYROLL").first()).toBeVisible();
    await button(page, "More").click();
    await page.getByRole("menuitem", { name: "Recent changes" }).click();
    await page.getByRole("dialog").getByRole("button", { name: /^Undo.*june\.pdf/ }).click();
    await button(page.getByRole("dialog", { name: /^Undo/ }), "Undo").click();
    await expect(page.getByRole("dialog")).toContainText("Nothing was changed yet.");
    await button(page.getByRole("dialog"), "Close").click();
    await expect(row(page, "STREET PIANO")).toHaveCount(0);
    await go(page, { kind: "import" });
    await expect(file(page, "june.pdf")).toHaveCount(0);
  });

  test("a file in the wrong account is removed, and imported into the right one", async ({ page }) => {
    await choose(page, "june.pdf");
    await pickAccount(page, "june.pdf", "Rainy day (USD)");
    await importButton(page).click();
    await expect(file(page, "june.pdf")).toContainText("in Rainy day");
    await button(page, "More for june.pdf").click();
    await page.getByRole("menuitem", { name: "Remove statement…" }).click();
    const question = page.getByRole("dialog", { name: "Remove june.pdf?" });
    await expect(question).toContainText("3 payments will go.");
    await button(question, "Remove 3 payments").click();
    await expect(file(page, "june.pdf")).toHaveCount(0);
    await choose(page, "june.pdf");
    await pickAccount(page, "june.pdf");
    await importButton(page).click();
    await expect(file(page, "june.pdf")).toContainText("3 added");
    await expect(file(page, "june.pdf")).toContainText("in Everyday");
  });

  test("an error while reading keeps the file, and Try again reads it", async ({ page }) => {
    await page.evaluate(async () => {
      const { commands } = (window as any).app;
      const real = commands.preview_statement;
      commands.preview_statement = () => {
        commands.preview_statement = real;
        throw "the file is in use";
      };
    });
    await choose(page, "june.pdf");
    await expect(file(page, "june.pdf").getByRole("alert")).toContainText("The file is in use.");
    await button(file(page, "june.pdf"), "Try again").click();
    await expect(file(page, "june.pdf")).toContainText("A question for you");
  });
});

test("from the first start to sorted payments, without help", async ({ page }) => {
  await start(page, { __mockEmpty: true });
  await expect(title(page)).toHaveText("Welcome to zanto");
  await page.getByRole("combobox", { name: "Currency" }).selectOption("USD");
  await button(page, "Continue").click();
  await expect(page.getByRole("heading", { name: "Your first account" })).toBeFocused();
  await expect(button(page, "Continue")).toBeDisabled();
  await page.getByLabel("Name", { exact: true }).fill("My bank");
  // Another page in between: what was typed is still there.
  await go(page, { kind: "budgets" });
  await page.keyboard.press("ControlOrMeta+[");
  await expect(page.getByLabel("Name", { exact: true })).toHaveValue("My bank");
  await button(page, "Continue").click();
  await choose(page, "june.pdf");
  await expect(file(page, "june.pdf")).toContainText("My bank");
  await importButton(page).click();
  await expect(page.getByRole("heading", { name: "3 payments from 18 Dec 2026 to 19 Dec 2026" })).toBeVisible();
  // The statement brought the balance, so it isn't asked.
  await expect(page.getByLabel(/^How much is in it today/)).toHaveCount(0);
  await page.getByRole("combobox", { name: "Category for HARBOR DENTAL" }).selectOption("Health");
  await expect(page.getByRole("combobox", { name: "Category for HARBOR DENTAL" })).toHaveCount(0);
  await button(page, "See your overview").click();
  await expect(title(page)).toHaveText("Overview");
  await expect(button(page, /^Spent/).first()).toContainText("96.20");
  await expect(button(page, /^Health/)).toContainText("60.00");
  await expect(page.getByText(/Set up step by step/)).toHaveCount(0);
});

test("without an account, Import makes one first", async ({ page }) => {
  await start(page, { __mockEmpty: true });
  await button(page, "Skip").click();
  await go(page, { kind: "import" });
  await drop(page, "june.pdf");
  await expect(file(page, "june.pdf")).toContainText("First tell zanto about the account this file is from.");
  await button(file(page, "june.pdf"), "Add an account").click();
  const sheet = page.getByRole("dialog", { name: "Add an account" });
  await sheet.getByLabel("Name", { exact: true }).fill("My bank");
  await sheet.getByRole("combobox", { name: "Currency" }).selectOption("USD");
  await button(sheet, "Add").click();
  await expect(file(page, "june.pdf")).toContainText("Balance checked");
});

test("a first payment by hand makes the account first", async ({ page }) => {
  await start(page, { __mockEmpty: true });
  await go(page, { kind: "transactions" });
  await button(page, "Add a payment").click();
  const account = page.getByRole("dialog", { name: "First, your account" });
  await account.getByLabel("Name", { exact: true }).fill("Pocket");
  await account.getByRole("combobox", { name: "Kind" }).selectOption({ label: "Cash" });
  await account.getByRole("combobox", { name: "Currency" }).selectOption("USD");
  await button(account, "Add").click();
  const sheet = page.getByRole("dialog", { name: "Add a payment" });
  await sheet.getByLabel("Amount (USD)").fill("3.20");
  await sheet.getByLabel("Name", { exact: true }).fill("Kiosk");
  await button(sheet, "Add").click();
  await expect(row(page, "Kiosk")).toContainText("−3.20");
});
