import { test, expect, type Page } from "@playwright/test";
import { closed } from "./app";
import { answer, bar, button, choose, drop, file, go, group, row, start, tab, title, toast } from "./finance";

const importButton = (page: Page) => bar(page).getByRole("button", { name: /^Import( \d+ files)?$/ });
const pickAccountOnly = (page: Page, name: string) =>
  file(page, name).getByRole("combobox", { name: "Which account is this from?" }).selectOption({ label: "Everyday (USD)" });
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

  test("a short date can begin with the year", async ({ page }) => {
    await choose(page, "unclear-years.csv");
    const years = file(page, "unclear-years.csv");
    await years.getByRole("combobox", { name: "Which account is this from?" }).selectOption({ label: "Everyday (USD)" });
    await years.getByLabel("The year: 26-12-18 is from 2026").check();
    await button(years, "Continue").click();
    await expect(years).toContainText("How zanto read this: Year first");
  });

  test("an impossible order of day and month isn't offered", async ({ page }) => {
    await choose(page, "unclear-years-only.csv");
    const short = file(page, "unclear-years-only.csv");
    await expect(short.getByLabel("The day: 1 December")).toBeVisible();
    await expect(short.getByLabel(/^The year: 26-12-18/)).toBeVisible();
    await expect(short.getByLabel("The month: 12 January")).toHaveCount(0);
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
    await expect(file(page, "unsigned.csv")).toContainText("Your answer counts for every amount in this file without a plus or minus.");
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

  test("kinds of payments and fees are asked about with a line of the file", async ({ page }) => {
    await choose(page, "kinds-fees.csv");
    const kinds = file(page, "kinds-fees.csv");
    await pickAccountOnly(page, "kinds-fees.csv");
    await expect(kinds).toContainText("Each answer counts for every payment of that kind in this file.");
    await kinds.getByRole("group", { name: /^Fee, for example / }).getByLabel("I spent it").check();
    await expect(button(kinds, "Continue")).toBeDisabled();
    await kinds.getByRole("group", { name: /^Interest, for example / }).getByLabel("I received it").check();
    await kinds.getByRole("group", { name: /with a fee of 1\.50: is the fee part of/ }).getByLabel("No, it was charged on top").check();
    await button(kinds, "Continue").click();
    await expect(kinds).toContainText("See all 3 payments");
  });

  test("a file that seems to be of another account is asked about, and can get another one", async ({ page }) => {
    await choose(page, "cardlike.pdf");
    const card = file(page, "cardlike.pdf");
    await pickAccount(page, "cardlike.pdf");
    await expect(card).toContainText("This looks like a credit card statement, but Everyday is a bank account.");
    await card.getByLabel("No, from another account").check();
    await expect(button(card, "Continue")).toBeDisabled();
    await pickAccount(page, "cardlike.pdf", "Blue card (USD)");
    await expect(card).toContainText("See all 3 payments");
    await expect(card).toContainText("Blue card");

    await choose(page, "elsewhere.csv");
    const same = file(page, "elsewhere.csv");
    await pickAccount(page, "elsewhere.csv", "Rainy day (USD)");
    await expect(same).toContainText("These payments are already in Everyday.");
    await same.getByLabel("Yes", { exact: true }).check();
    await button(same, "Continue").click();
    await expect(same).toContainText("See all 3 payments");
  });

  test("a statement in another currency gets another account", async ({ page }) => {
    await choose(page, "dirhams.pdf");
    const wrong = file(page, "dirhams.pdf");
    await pickAccount(page, "dirhams.pdf");
    await expect(wrong.getByRole("alert")).toContainText("This statement is in AED, but this account is in USD.");
    await expect(wrong.getByRole("combobox", { name: "Which account is this from?" })).toBeVisible();
    await expect(button(wrong, "Add an account")).toBeVisible();
  });

  test("what zanto noticed in a file is said", async ({ page }) => {
    await choose(page, "twin-zero-nobalance.csv");
    const twin = file(page, "twin-zero-nobalance.csv");
    await pickAccount(page, "twin-zero-nobalance.csv");
    await expect(twin).toContainText("1 line without an amount left out: line 5.");
    await expect(twin).toContainText("zanto didn't find both the start and the end balance.");
    await importButton(page).click();
    await expect(twin).toContainText("the same payments as in june.pdf");
    // Still there to read.
    await expect(twin).toContainText("1 line without an amount left out: line 5.");
  });

  test("a line that may be no payment is asked about, and stays named after the import", async ({ page }) => {
    await choose(page, "totals.csv");
    const totals = file(page, "totals.csv");
    await pickAccountOnly(page, "totals.csv");
    await expect(totals).toContainText("A line like this can be a sum, belong to another table, or repeat a payment.");
    await totals.getByRole("group", { name: "Is this line one of your payments?" }).getByLabel("No, leave it out").check();
    await button(totals, "Continue").click();
    await expect(totals).toContainText("You left out 1 line: 2026-12-19 Total -96.20.");
    await importButton(page).click();
    await expect(totals).toContainText("3 added");
    await expect(totals).toContainText("You left out 1 line: 2026-12-19 Total -96.20.");
  });

  test("a line that zanto can't read is shown, and no balance is asked for", async ({ page }) => {
    await choose(page, "unread.pdf");
    const unread = file(page, "unread.pdf");
    await pickAccount(page, "unread.pdf");
    await expect(unread).toContainText("Not checked");
    await expect(unread).toContainText("zanto didn't read 1 line");
    await expect(unread).toContainText("Compare them with your statement before you import them.");
    await expect(unread.getByLabel("Start balance")).toHaveCount(0);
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
    // To what else needs the user.
    await expect(tab(page, "Needs you")).toHaveAttribute("aria-current", "true");
    await expect(title(page)).toBeFocused();
    await tab(page, "Add files").click();
    await expect(file(page, "broken.csv")).toContainText("Balance checked");
  });

  test("a balance that doesn't add up is accepted only after a second question", async ({ page }) => {
    await tab(page, "Needs you").click();
    await button(page, "Check everyday-august.csv").click();
    await expect(title(page)).toHaveText("everyday-august.csv");
    await button(page, "Add anyway…").click();
    const question = page.getByRole("dialog", { name: "Add it although it doesn't add up?" });
    await button(question, "Cancel").click();
    await expect(title(page)).toHaveText("everyday-august.csv");
    await button(page, "Add anyway…").click();
    await button(question, "Add anyway").click();
    await expect(title(page)).toHaveText("Import");
    await tab(page, "Imported").click();
    await expect(page.getByRole("listitem").filter({ hasText: "everyday-august.csv" })).toContainText("Accepted by you");
    // Still to compare.
    await go(page, { kind: "import", tab: "todo", group: "unchecked" });
    await expect(button(page, "I checked everyday-august.csv")).toBeVisible();
  });

  test("a pair counts twice until the user decides", async ({ page }) => {
    await go(page, { kind: "import", tab: "todo", group: "pairs" });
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
    await go(page, { kind: "import", tab: "todo", group: "pairs" });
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
    await expect(title(page)).toBeFocused();
    // The next group opens by itself.
    await expect(button(page, "Check everyday-august.csv")).toBeVisible();
  });

  test("the question before removing says how many the user had changed", async ({ page }) => {
    await page.evaluate(() => (window as any).app.ipc.financeAction("update_transaction", { id: 34, set: { note: "Mine" } }));
    await tab(page, "Imported").click();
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
    await tab(page, "Imported").click();
    await button(page, "More for june.pdf").click();
    await page.getByRole("menuitem", { name: "Remove statement…" }).click();
    const question = page.getByRole("dialog", { name: "Remove june.pdf?" });
    await expect(question).toContainText("3 payments will go.");
    await button(question, "Remove 3 payments").click();
    await expect(button(page, "More for june.pdf")).toHaveCount(0);
    await tab(page, "Add files").click();
    await expect(file(page, "june.pdf")).toHaveCount(0);
    await choose(page, "june.pdf");
    await pickAccount(page, "june.pdf");
    await importButton(page).click();
    await expect(file(page, "june.pdf")).toContainText("3 added");
    await expect(file(page, "june.pdf")).toContainText("in Everyday");
  });

  test("new files are on top, those with a question first, and Import stays in view", async ({ page }) => {
    await page.setViewportSize({ width: 1000, height: 600 });
    const names = () => page.getByRole("main").getByRole("heading", { level: 3 }).allInnerTexts();
    await choose(page, "scan.pdf", "june.pdf", "nobalance.csv");
    await expect.poll(names).toEqual(["june.pdf", "nobalance.csv", "scan.pdf"]);
    await expect(bar(page)).toContainText("2 files need an answer");
    await expect(importButton(page)).toHaveCount(0);
    await pickAccount(page, "june.pdf");
    await expect(importButton(page)).toHaveText("Import 2 files");
    await choose(page, "unclear.csv");
    // An answered one keeps its place.
    await expect.poll(names).toEqual(["unclear.csv", "june.pdf", "nobalance.csv", "scan.pdf"]);
    await expect(file(page, "unclear.csv")).toBeInViewport();
    await expect(bar(page)).toContainText("2 files ready, 1 needs an answer");
    const main = page.getByRole("main");
    for (const at of ["top", "end"]) {
      await main.evaluate((el, at) => (el.scrollTop = at === "top" ? 0 : el.scrollHeight), at);
      await expect(importButton(page)).toBeInViewport({ ratio: 1 });
      await expect(tab(page, "Needs you")).toBeInViewport({ ratio: 1 });
    }
    // To the question, below the tabs and above the bar.
    await button(bar(page), "1 needs an answer").click();
    const first = file(page, "unclear.csv").getByRole("combobox", { name: "Which account is this from?" });
    await expect(first).toBeFocused();
    expect((await first.boundingBox())!.y).toBeGreaterThan((await tab(page, "Imported").boundingBox())!.y + 30);
  });

  test("after the import the bar leads on, and Undo doesn't cover it", async ({ page }) => {
    await choose(page, "june.pdf");
    await pickAccount(page, "june.pdf");
    await importButton(page).click();
    await expect(bar(page)).toContainText("3 payments added.");
    // Also when the list is long, and the bar at the bottom of the window.
    for (const height of [720, 380]) {
      await page.setViewportSize({ width: 1000, height });
      await expect(async () => {
        const [undo, at] = [(await toast(page).boundingBox())!, (await bar(page).boundingBox())!];
        expect(undo.y + undo.height).toBeLessThanOrEqual(at.y);
        expect(at.y + at.height).toBe(height);
      }).toPass();
      await expect(bar(page)).toBeInViewport({ ratio: 1 });
    }
    // One statement is waiting: exactly that one opens.
    await button(bar(page), "Check 1 statement").click();
    await expect(title(page)).toHaveText("everyday-august.csv");
    await page.evaluate(() => (window as any).app.ipc.financeAction("discard_statement", { id: 11 }));
    await go(page, { kind: "import" });
    await button(bar(page), "Decide 2 questions").click();
    await expect(page.getByRole("group", { name: /^Is this/ })).toHaveCount(2);
    await page.evaluate(async () => {
      const { ipc } = (window as any).app;
      const { matches } = await ipc.financeQuery("reviews");
      await ipc.financeAction("reject_matches", { ids: matches.map((m: any) => m.id) });
    });
    await tab(page, "Add files").click();
    await button(bar(page), "See your overview").click();
    await expect(title(page)).toHaveText("Overview");
  });

  test("Needs you: one group open at a time, the menu says the same number, and it gets empty", async ({ page }) => {
    await tab(page, "Needs you").click();
    await expect(tab(page, "Needs you")).toHaveText(/5/);
    await expect(button(page, "Import, 5 waiting for you")).toBeVisible();
    const open = page.getByRole("main").getByRole("heading", { level: 2 });
    await expect(open).toHaveText("Statements that don't add up");
    await group(page, "Different balances").click();
    await expect(open).toHaveText("Different balances");
    await button(page, "Keep mine").click();
    await expect(group(page, "Different balances")).toHaveCount(0);
    await group(page, "Not checked").click();
    await button(page, /^I checked /).click();
    await expect(tab(page, "Needs you")).toHaveText(/3/);
    await expect(button(page, "Import, 3 waiting for you")).toBeVisible();
    // The last ones.
    await page.evaluate(async () => {
      const { ipc } = (window as any).app;
      await ipc.financeAction("discard_statement", { id: 11 });
      const { matches } = await ipc.financeQuery("reviews");
      await ipc.financeAction("reject_matches", { ids: matches.map((m: any) => m.id) });
    });
    await expect(page.getByText("Nothing needs you.")).toBeVisible();
    await expect(tab(page, "Needs you")).toHaveText(/^\s*Needs you\s*$/);
  });

  test("back opens the same tab, and files dropped on another tab are shown", async ({ page }) => {
    await tab(page, "Imported").click();
    await button(page, "View payments of everyday-november.pdf").click();
    await expect(title(page)).toHaveText("Transactions");
    await page.keyboard.press("ControlOrMeta+[");
    await expect(tab(page, "Imported")).toHaveAttribute("aria-current", "true");
    await drop(page, "june.pdf");
    await expect(tab(page, "Add files")).toHaveAttribute("aria-current", "true");
    await expect(file(page, "june.pdf")).toBeVisible();
  });

  test("a statement without a balance is checked by the user on its own page", async ({ page }) => {
    await tab(page, "Needs you").click();
    await group(page, "Not checked").click();
    await button(page, /^Compare /).click();
    await button(page, "I checked these payments").click();
    await expect(page.getByRole("main")).toContainText("Checked by you");
    await expect(button(page, "I checked these payments")).toHaveCount(0);
    // Not lost, and back to where the user came from.
    await expect(page.locator("main :focus")).toHaveCount(1);
    await button(page, "Needs you").click();
    await expect(tab(page, "Needs you")).toHaveAttribute("aria-current", "true");
    await go(page, { kind: "import", statementId: 1 });
    await button(page, "Imported").click();
    await expect(tab(page, "Imported")).toHaveAttribute("aria-current", "true");
  });

  test("the names of all groups stay on top, however long one is", async ({ page }) => {
    await answer(page, "finance_query", (a: any, q: any) => (q.name === "reviews" ? { ...a, matches: Array.from({ length: 25 }, (_, i) => ({ ...a.matches[0], id: 1000 + i })) } : a));
    await go(page, { kind: "overview" });
    await go(page, { kind: "import", tab: "todo", group: "pairs" });
    await expect(page.getByRole("group", { name: /^Is this/ })).toHaveCount(20);
    for (const name of ["Don't add up", "Different balances", "May belong together", "Not checked"]) await expect(group(page, name)).toBeInViewport({ ratio: 1 });
  });

  test("the account the user came for ends with another tab, for the text and for the files", async ({ page }) => {
    const come = async () => {
      await go(page, { kind: "accounts" });
      await button(page, "More for Rainy day").click();
      await page.getByRole("menuitem", { name: "Import a statement" }).click();
      await expect(page.getByText("Drop the statements of Rainy day here.")).toBeVisible();
    };
    await come();
    await tab(page, "Imported").click();
    await tab(page, "Add files").click();
    await expect(page.getByText(/^Drop the statements of/)).toHaveCount(0);
    await choose(page, "nobalance.csv");
    await expect(file(page, "nobalance.csv")).toContainText("Which account is this from?");
    // Coming again chooses it again.
    await come();
  });

  test("the file the user types in doesn't move, and keeps the focus", async ({ page }) => {
    // One account, so that the first file has no question.
    await go(page, { kind: "accounts" });
    await button(page, "More for Rainy day").click();
    await page.getByRole("menuitem", { name: "Import a statement" }).click();
    await page.evaluate(() => {
      const w = window as any;
      const real = w.app.commands.preview_statement;
      w.app.commands.preview_statement = async (a: any) => {
        if (/unclear/.test(a.path)) await new Promise((r) => (w.__read = r));
        return real(a);
      };
    });
    await choose(page, "nobalance.csv", "unclear.csv");
    const field = file(page, "nobalance.csv").getByLabel("Start balance");
    await field.pressSequentially("10");
    const y = (await field.boundingBox())!.y;
    await page.evaluate(() => (window as any).__read());
    await expect(file(page, "unclear.csv")).toContainText("A question for you");
    await page.keyboard.type("00");
    await expect(field).toHaveValue("1000");
    expect((await field.boundingBox())!.y).toBe(y);
  });

  test("the bar tells about the last import only, and what failed isn't ready", async ({ page }) => {
    await choose(page, "june.pdf");
    await pickAccount(page, "june.pdf");
    // After an answer the focus stays in the file.
    await expect(file(page, "june.pdf").locator(":focus")).toHaveCount(1);
    await importButton(page).focus();
    await page.keyboard.press("Enter");
    await expect(bar(page)).toContainText("3 payments added.");
    await expect(bar(page).locator(":focus")).toHaveCount(1);
    await choose(page, "nobalance.csv");
    await pickAccount(page, "nobalance.csv");
    await importButton(page).click();
    await expect(bar(page)).toContainText("No new payments.");
    await go(page, { kind: "accounts" });
    await expect(bar(page)).toHaveCount(0);
    await page.keyboard.press("ControlOrMeta+[");
    await expect(file(page, "june.pdf")).toContainText("3 added");
    await expect(bar(page)).toHaveCount(0);
    await answer(page, "import_statement", () => { throw "the disk is full"; });
    await choose(page, "broken.csv");
    await pickAccount(page, "broken.csv");
    await importButton(page).click();
    await expect(file(page, "broken.csv").getByRole("alert")).toContainText("The disk is full.");
    await expect(importButton(page)).toHaveCount(0);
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
  // However many shops there are.
  await page.setViewportSize({ width: 900, height: 400 });
  await expect(button(bar(page), "See your overview")).toBeInViewport({ ratio: 1 });
  await button(page, "See your overview").click();
  await button(page, "Not now").click();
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

test("a scanned statement needs a yes for every payment and both balances", async ({ page }) => {
  await start(page);
  await go(page, { kind: "import" });
  await choose(page, "photographed.pdf");
  await pickAccountOnly(page, "photographed.pdf");
  await button(file(page, "photographed.pdf"), "Continue").click();
  await expect(file(page, "photographed.pdf")).toContainText("A scan, to check");
  await importButton(page).click();
  await button(file(page, "photographed.pdf"), "Check it").click();

  const add = page.getByRole("button", { name: "Add to my payments" });
  const rows = page.getByRole("list", { name: "Scanned payments" });
  await expect(page.getByRole("img", { name: "Page 1 of the scanned statement" })).toBeVisible();
  await expect(page.locator("[data-frame]")).toBeVisible();
  await expect(rows).toContainText("Read in two ways: 60.00 or 68.00");
  await expect(add).toBeDisabled();
  await expect(page.getByRole("button", { name: "Add anyway…" })).toHaveCount(0);

  // A correction is a yes to that payment.
  await rows.getByRole("button", { name: /^Correct HARBOR DENTAL/ }).click();
  const sheet = page.getByRole("dialog");
  await sheet.getByLabel("Amount (USD)").fill("50");
  await button(sheet, "Save").click();
  await expect(page.getByText("2 payments left to check")).toBeVisible();

  await rows.getByRole("button", { name: /^Yes, GREEN BASKET/ }).focus();
  await page.keyboard.press("Enter");
  await expect(rows.getByRole("button", { name: /^Yes, STREET PIANO/ })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByText("Every payment is checked")).toBeVisible();
  await expect(add).toBeDisabled();

  await button(page.getByRole("main"), "Yes, balance at the start is right").click();
  await expect(add).toBeDisabled();
  await page.getByRole("textbox", { name: "Balance at the end" }).fill("913.80");
  await page.getByRole("textbox", { name: "Balance at the end" }).press("Enter");
  await expect(add).toBeEnabled();
  await add.click();
  await expect(toast(page)).toContainText("3 payments added");
});
