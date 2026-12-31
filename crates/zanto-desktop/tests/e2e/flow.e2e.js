// @ts-nocheck: the globals of WebdriverIO have no types without another package.
// The joined flow of the forms: the real window, Rust code and database, with a scripted model.
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { button, changes, choose, field, idle, lines, menu, payments, put, query, question, said, say, setUp, shot, stop, today } from "./app.js";
import { CLAIM } from "./fake-ollama.js";

const tea = { name: "tea", account: "Travel", currency: "EUR", direction: "out", minor: 460, date: today, transfer: 0 };
const coffee = { name: "coffee", account: "Everyday", currency: "USD", direction: "out", minor: 500, date: today, transfer: 0 };
const moved = [
  { name: "Transfer to Travel", account: "Everyday", currency: "USD", direction: "out", minor: 10000, date: today, transfer: 1 },
  { name: "Transfer from Everyday", account: "Travel", currency: "EUR", direction: "in", minor: 9000, date: today, transfer: 1 },
];
const title = () => question().$("p");
/** All the text of the page. */
const chat = () => $("body").getText();
const first = async (all) => (await all)[0];

describe("asking for values, from the window to the database", () => {
  before(async () => {
    await setUp();
    assert.deepEqual(payments(), []);
  });

  it("1. asks again for the amount in the account's currency, then asks yes or no", async () => {
    await say("I spent 5 dollars on tea");
    await question().waitForDisplayed();
    assert.equal(await field(question(), "Name").getValue(), "tea");
    assert.equal(await field(question(), "Amount").getValue(), "5");
    assert.equal(await field(question(), "Account").getValue(), "");
    await shot("tea-form");

    await choose(field(question(), "Account"), "Travel");
    await shot("tea-form-travel-chosen");
    await button("Send", question()).click();
    await browser.waitUntil(async () => (await title().getText()).includes("EUR"));
    assert.match(await title().getText(), /EUR.*dollars/);
    assert.equal(await field(question(), "Amount").getValue(), "");
    assert.deepEqual(payments(), []);
    await shot("tea-form-back-without-amount");

    await field(question(), "Amount").setValue("4.60");
    await button("Send", question()).click();
    await button("Add", question()).waitForDisplayed();
    // What will happen, not yet what has.
    assert.deepEqual(await lines(title()), ["Add this payment to Travel?", `tea, out 4.60 EUR, ${today}`, "You wrote dollars."]);
    assert.deepEqual(payments(), []);
    await shot("tea-yes-or-no");

    await button("Add", question()).click();
    await idle();
    await (await first(changes("tea"))).waitForDisplayed();
    assert.deepEqual(payments(), [tea]);
    assert.equal(await said("tea"), `Added: tea, out 4.60 EUR, ${today}`);
    // zanto's line, not the model's sentence.
    assert.match(await chat(), /Added the payment, dated \d{1,2} [A-Z][a-z]{2} \d{4}\./);
    assert.ok(!(await chat()).includes(CLAIM));
    assert.ok(!JSON.stringify(query("SELECT * FROM messages")).includes(CLAIM));
    await shot("tea-saved");
  });

  it("2. saves dollars into the dollar account without asking, and Undo takes it back", async () => {
    await say("I spent 5 dollars on coffee from Everyday");
    await browser.waitUntil(async () => (await changes("coffee")).length === 1);
    await idle();
    assert.equal(await question().isExisting(), false);
    assert.deepEqual(payments(), [tea, coffee]);
    assert.equal(await said("coffee"), `Added: coffee, out 5.00 USD, ${today}`);
    await shot("coffee-saved-without-question");

    const card = await first(changes("coffee"));
    await button("Undo", card).click();
    await card.$("span=Undone").waitForDisplayed();
    assert.deepEqual(payments(), [tea]);
    await shot("coffee-undone");
  });

  it("2. also asks for the amount in an account's currency if another one was written", async () => {
    const before = payments();
    /** The lines above the answers that say what was done. */
    const work = async () => (await $$("summary").map((s) => s.getText())).filter((t) => /(payment|transfer)/i.test(t));
    await say("I spent 5 euros on cake from Everyday");
    await question().waitForDisplayed();
    assert.equal(await title().getText(), "Add a payment. Everyday is in USD, but you wrote euros. Enter the amount in the currency of the account you choose.");
    assert.equal(await field(question(), "Amount").getValue(), "");
    assert.equal(await field(question(), "Account").getValue(), "Everyday");
    assert.equal((await work()).at(-1), "Adding a payment…");
    await shot("cake-form");
    await button("Skip", question()).click();
    await idle();
    assert.deepEqual(payments(), before);
    assert.equal((await work()).at(-1), "Skipped: adding a payment");
    await shot("cake-skipped");
  });

  it("3. needs the amount that arrives for a transfer between currencies", async () => {
    await say("move 100 dollars from Everyday to Travel");
    await question().waitForDisplayed();
    assert.equal(await field(question(), "Amount").getValue(), "100");
    assert.equal(await field(question(), "Amount that arrives").getValue(), "");
    await button("Send", question()).click();
    const alert = question().$('[role="alert"]');
    await alert.waitForDisplayed();
    assert.equal(await alert.getText(), 'Fill in "Amount that arrives".');
    assert.deepEqual(payments(), [tea]);
    await shot("transfer-needs-what-arrives");

    await field(question(), "Amount that arrives").setValue("90");
    await button("Send", question()).click();
    await browser.waitUntil(async () => payments().length === 3);
    await idle();
    assert.equal(await question().isExisting(), false);
    assert.deepEqual(payments().slice(1), moved);
    assert.equal(await said("transfer of"), `Added a transfer of 100.00 USD from Everyday to Travel, 90.00 EUR arrives, ${today}`);
    await shot("transfer-saved");
  });

  for (const how of ["Skip", "Stop"]) {
    it(`4. saves nothing after ${how}`, async () => {
      const before = payments();
      await say("I spent 7 euros on lunch");
      await question().waitForDisplayed();
      await shot(`lunch-form-before-${how.toLowerCase()}`);
      await (how === "Skip" ? button("Skip", question()) : stop()).click();
      await question().waitForExist({ reverse: true });
      await idle();
      assert.deepEqual(payments(), before);
      // Skip ends the answer with zanto's line; Stop as before.
      if (how === "Skip") assert.ok((await chat()).includes("Nothing was added."));
      assert.ok(!(await chat()).includes(CLAIM));
      await shot(`lunch-after-${how.toLowerCase()}`);
    });
  }

  it("4. shows that it works on, and Stop keeps zanto's line for what was saved", async () => {
    const added = async () => (await chat()).match(/Added the payment/g).length;
    const before = await added();
    await say("I spent 3 dollars on juice from Everyday");
    await (await $("p=Thinking…")).waitForDisplayed();
    await browser.waitUntil(async () => (await changes("juice")).length === 1);
    await (await $("p=Thinking…")).waitForDisplayed();
    assert.equal(await added(), before);
    await shot("juice-saved-and-the-model-goes-on");

    const pressed = Date.now();
    await stop().click();
    await idle();
    assert.ok(Date.now() - pressed < 3000, "Stop took long");
    assert.equal(await added(), before + 1);
    await (await $("p=Stopped.")).waitForDisplayed();
    await shot("juice-stopped");
  });

  it("5. shows on the Transactions page what the database holds", async () => {
    await menu("Transactions").click();
    await $("h1=Transactions").waitForDisplayed();
    const rows = () => $$('table[aria-label="Payments"] tbody tr[role="row"] td:first-child');
    await browser.waitUntil(async () => (await rows()).length === payments().length);
    await shot("transactions");
    const shown = await browser.execute(() =>
      [...document.querySelectorAll('table[aria-label="Payments"] tbody tr')]
        .map((row) => [...row.querySelectorAll("td")].map((cell) => (cell.querySelector("[data-name]") ?? cell).textContent.trim()))
        .filter((cells) => cells.length)
        // The name is the row's button; for a transfer the next cell says which way it went.
        .map((cells) => ({ name: cells[1], way: cells[2], account: cells[3], amount: cells[4] })),
    );
    const held = payments().map((p) => ({
      ...p,
      amount: `${p.direction === "in" ? "+" : "−"}${(p.minor / 100).toFixed(2)} ${p.currency}`,
    }));
    const key = (row) => [row.account, row.name, row.amount.replace(/\s/g, " ")].join(" | ");
    assert.deepEqual(shown.map(key).sort(), held.map(key).sort());
    const ways = shown.filter((row) => row.name.startsWith("Transfer ")).map((row) => `${row.account}: ${row.way}`);
    assert.deepEqual(ways.sort(), ["Everyday: To Travel", "Travel: From Everyday"]);
  });

  // The example of spec 13, on top of what the steps before have saved.
  it("6. keeps a deposit in another currency beside the payments", async () => {
    const sheet = () => $('[role="dialog"]');
    const gone = () => sheet().waitForExist({ reverse: true });
    await menu("Accounts").click();
    await button("Add an account").click();
    await field(sheet(), "Name").setValue("Pune deposit");
    await choose(field(sheet(), "Kind"), "Deposit or investment");
    await choose(field(sheet(), "Currency"), "INR");
    await field(sheet(), "What it is worth").setValue("200000");
    // Yesterday, so that every payment of today comes after the typed balances.
    const yesterday = new Date(Date.parse(today) - 86_400_000).toISOString().slice(0, 10);
    await put(field(sheet(), "On"), yesterday);
    await shot("deposit-add");
    await button("Add", sheet()).click();
    await gone();

    await $('button[aria-label="Type the balance of Everyday"]').click();
    await field(sheet(), "Balance").setValue("5000");
    await put(field(sheet(), "On"), yesterday);
    await button("Save", sheet()).click();
    await gone();
    await put($('input[aria-label="Rate of EUR in USD"]'), "1.1");
    await put($('input[aria-label="Rate of INR in USD"]'), "0.012");
    await browser.waitUntil(() => query("SELECT * FROM fin_rates").length === 2);

    await menu("Transactions").click();
    await button("Add a payment").click();
    await choose(field(sheet(), "Account"), "Everyday");
    await field(sheet(), "Amount (USD)").setValue("1000");
    await field(sheet(), "Name").setValue("NEFT TD 4471");
    await button("Add", sheet()).click();
    await gone();

    /** What the database holds, in cents: what each account should show, and the sums. */
    const expected = () => {
      const signed = (p) => (p.direction === "in" ? p.minor : -p.minor);
      const of = (account) => payments().filter((p) => p.account === account).reduce((n, p) => n + signed(p), 0);
      const [typed] = query("SELECT amount_minor AS minor FROM fin_balances ORDER BY balance_date DESC LIMIT 1");
      const all = { Everyday: 500_000 + of("Everyday"), Travel: of("Travel"), "Pune deposit": typed.minor + of("Pune deposit") };
      const everything = all.Everyday + Math.round(all.Travel * 1.1) + Math.round(all["Pune deposit"] * 0.012);
      // Spent: dollars out that no transfer took.
      const spent = query(`SELECT COALESCE(SUM(t.amount_minor), 0) AS minor FROM fin_ledger t JOIN fin_accounts a ON a.id = t.account_id
        WHERE a.currency = 'USD' AND t.direction = 'out' AND t.transfer_id IS NULL AND t.excluded IS NULL`)[0].minor;
      return { all, everything, spent };
    };
    /** Every amount has two decimals, in any number format of the Mac. */
    const cents = (text) => (text.includes("−") ? -1 : 1) * Number(text.replace(/\D/g, ""));
    async function compare(when) {
      const { all, everything, spent } = expected();
      await menu("Accounts").click();
      await $("h3=Pune deposit").waitForDisplayed();
      const accounts = () =>
        browser.execute(() => ({
          cards: [...document.querySelectorAll("main li")]
            .filter((li) => li.querySelector("h3"))
            .map((li) => [li.querySelector("h3").textContent, li.querySelector("button.font-display").textContent]),
          sums: [...document.querySelectorAll('section[aria-label="All accounts together"] > div')].map((d) => [d.children[0].textContent, d.children[1].textContent]),
        }));
      const total = (shown) => cents(Object.fromEntries(shown.sums)["Everything, at your rates"] ?? "");
      await browser.waitUntil(async () => total(await accounts()) === everything);
      const card = await accounts();
      assert.deepEqual(Object.fromEntries(card.cards.map(([name, text]) => [name, cents(text)])), all, when);
      await shot(`deposit-accounts-${when}`);

      await menu("Overview").click();
      await $("h2=Accounts").waitForDisplayed();
      const eye = $('button[aria-label="Hide amounts"]');
      if ((await eye.getAttribute("aria-pressed")) === "true") await eye.click();
      const overview = () =>
        browser.execute(() => ({
          rows: [...document.querySelectorAll("main ul button")]
            .map((b) => [b.querySelector("span > span")?.textContent, b.lastElementChild.textContent])
            .filter(([name]) => ["Everyday", "Travel", "Pune deposit"].includes(name)),
          sums: [...document.querySelectorAll("main dl > div")].map((d) => [d.querySelector("dt").firstChild.textContent, d.querySelector("dd").textContent]),
          spent: document.querySelector('section[aria-label^="Numbers of"] button > span:nth-child(2)').textContent,
          currencies: [...document.querySelectorAll('select[aria-label="Currency"] option')].map((o) => o.value),
        }));
      await browser.waitUntil(async () => cents((await overview()).spent) === spent);
      const shown = await overview();
      assert.deepEqual(Object.fromEntries(shown.rows.map(([name, text]) => [name, cents(text)])), all, when);
      assert.equal(total(shown), everything, when);
      assert.equal(cents(Object.fromEntries(shown.sums)["Together in INR"]), all["Pune deposit"], when);
      // Only a deposit has rupees, so there is no month of them to choose.
      assert.deepEqual(shown.currencies, ["USD", "EUR"], when);
      await shot(`deposit-overview-${when}`);
      return { everything, spent };
    }

    const before = await compare("before");
    const rows = payments().length;
    await menu("Transactions").click();
    await $('table[aria-label="Payments"]').$("button=NEFT TD 4471").click();
    await button("This is a transfer…", sheet()).click();
    await $('input[value="account"]').click();
    await choose(field(sheet(), "Which account?"), "Pune deposit (INR)");
    await field(sheet(), "How much arrived (INR)?").setValue("83000");
    await shot("deposit-where-did-it-go");
    await button("Save as transfer", sheet()).click();
    await gone();
    await $("span*=Saved as a transfer. Pune deposit is now").waitForDisplayed();
    await shot("deposit-is-now");
    assert.equal(payments().length, rows + 1);
    assert.deepEqual(query("SELECT COUNT(*) AS n, COUNT(DISTINCT transfer_id) AS t FROM fin_transactions WHERE merchant = 'NEFT TD 4471' AND excluded IS NULL"), [{ n: 2, t: 1 }]);

    // Nothing is typed again: the balance of yesterday stays, and the transfer counts on top.
    const after = await compare("after");
    assert.equal(after.spent, before.spent - 100_000);
    assert.equal(after.everything, before.everything + 99_600);
    assert.deepEqual(query("SELECT amount_minor AS minor, balance_date AS date FROM fin_balances b JOIN fin_accounts a ON a.id = b.account_id WHERE a.name = 'Pune deposit'"), [
      { minor: 20_000_000, date: new Date(Date.parse(today) - 86_400_000).toISOString().slice(0, 10) },
    ]);
  });

  // 5,000 typed on a deposit, 400 paid into it later: 5,400, and 14,517.09 with the bank.
  it("7. moves a deposit's balance when a payment is marked as moved there", async () => {
    const sheet = () => $('[role="dialog"]');
    const gone = () => sheet().waitForExist({ reverse: true });
    const daysAgo = (n) => new Date(Date.parse(today) - n * 86_400_000).toISOString().slice(0, 10);
    async function add(name, kind, balanceLabel, balance, on) {
      await button("Add an account").click();
      await field(sheet(), "Name").setValue(name);
      await choose(field(sheet(), "Kind"), kind);
      await choose(field(sheet(), "Currency"), "GBP");
      await field(sheet(), balanceLabel).setValue(balance);
      await put(field(sheet(), "On"), on);
      await button("Add", sheet()).click();
      await gone();
    }
    await menu("Accounts").click();
    await add("Salary bank", "Bank account", "Balance", "9117.09", today);
    await add("Fixed deposit", "Deposit or investment", "What it is worth", "5000", daysAgo(56));

    await menu("Transactions").click();
    await button("Add a payment").click();
    await choose(field(sheet(), "Account"), "Salary bank");
    await field(sheet(), "Amount (GBP)").setValue("400");
    await field(sheet(), "Name").setValue("FD INSTALMENT");
    await put(field(sheet(), "Date"), daysAgo(31));
    await button("Add", sheet()).click();
    await gone();

    await $('table[aria-label="Payments"]').$("button=FD INSTALMENT").click();
    await button("This is a transfer…", sheet()).click();
    await $('input[value="account"]').click();
    await choose(field(sheet(), "Which account?"), "Fixed deposit");
    await button("Save as transfer", sheet()).click();
    await gone();
    await $("span*=Saved as a transfer. Fixed deposit is now").waitForDisplayed();

    await menu("Accounts").click();
    const card = () =>
      browser.execute(() => {
        const li = [...document.querySelectorAll("main li")].find((li) => li.querySelector("h3")?.textContent === "Fixed deposit");
        const bank = [...document.querySelectorAll("main li")].find((li) => li.querySelector("h3")?.textContent === "Salary bank");
        const sum = [...document.querySelectorAll('section[aria-label="All accounts together"] > div')].find((d) => d.children[0].textContent === "Together in GBP");
        return {
          deposit: li?.querySelector("button.font-display").textContent,
          bank: bank?.querySelector("button.font-display").textContent,
          together: sum?.children[1].textContent,
          line: li?.textContent.includes("and 1 transfer after it"),
        };
      });
    const cents = (text) => Number((text ?? "").replace(/\D/g, ""));
    await browser.waitUntil(async () => cents((await card()).deposit) === 540_000);
    const shown = await card();
    assert.equal(cents(shown.bank), 911_709);
    assert.equal(cents(shown.together), 1_451_709);
    assert.equal(shown.line, true);
    await shot("deposit-by-itself");
  });

  // Spec 14: 5,000 on 31 October, 1,000 typed for 13 November, booked by the bank on the 17th.
  it("8. asks about a payment that was typed and is in the statement days later", async () => {
    const sheet = () => $('[role="dialog"]');
    const gone = () => sheet().waitForExist({ reverse: true });
    const balance = () =>
      browser.execute(() => {
        const li = [...document.querySelectorAll("main li")].find((li) => li.querySelector("h3")?.textContent === "Rent");
        return Number((li?.querySelector("button.font-display").textContent ?? "").replace(/\D/g, ""));
      });
    const rent = () =>
      payments()
        .filter((p) => p.account === "Rent")
        .map((p) => `${p.date} ${p.name} ${p.minor}`)
        .sort();

    await menu("Accounts").click();
    await button("Add an account").click();
    await field(sheet(), "Name").setValue("Rent");
    await choose(field(sheet(), "Currency"), "USD");
    await field(sheet(), "Balance").setValue("5000");
    await put(field(sheet(), "On"), "2026-10-31");
    await button("Add", sheet()).click();
    await gone();

    await menu("Transactions").click();
    await button("Add a payment").click();
    await choose(field(sheet(), "Account"), "Rent");
    await field(sheet(), "Amount (USD)").setValue("1000");
    await field(sheet(), "Name").setValue("Landlord");
    await put(field(sheet(), "Date"), "2026-11-13");
    await button("Add", sheet()).click();
    await gone();

    await menu("Import").click();
    await $("h1=Import").waitForDisplayed();
    const csv = fileURLToPath(new URL("./rent.csv", import.meta.url));
    await browser.execute((path) => window.__TAURI_INTERNALS__.invoke("plugin:event|emit", { event: "tauri://drag-drop", payload: { paths: [path], position: { x: 0, y: 0 } } }), csv);
    const file = () => $('section[aria-label="rent.csv"]');
    await file().waitForDisplayed();
    await choose(field(file(), "Which account is this from?"), "Rent (USD)");
    await button("Continue", file()).click();
    await $('[aria-label="Next step"]').$("button=Import").click();
    await file().$("p*=1 question for you").waitForDisplayed();
    await shot("rent-one-question");

    await button("Decide 1 question").click();
    const card = () => $('[role="group"][aria-label^="Is this the same payment? The statement has it differently."]');
    await card().waitForDisplayed();
    assert.deepEqual(rent(), ["2026-11-01 FEE 200", "2026-11-13 Landlord 100000", "2026-11-17 TRF 88 100000", "2026-11-30 FEE 500"]);
    await shot("rent-the-question");
    await button("Same payment", card()).click();
    await card().waitForExist({ reverse: true });
    assert.deepEqual(rent(), ["2026-11-01 FEE 200", "2026-11-17 Landlord 100000", "2026-11-30 FEE 500"]);

    await menu("Accounts").click();
    await browser.waitUntil(async () => (await balance()) === 399_300);
    await shot("rent-counted-once");
  });

  it("9. draws what was spent as zanto adds it up, written as money", async () => {
    // The newest month with payments is this one.
    const month = payments().filter((p) => p.direction === "out" && !p.transfer && p.date.slice(0, 7) === today.slice(0, 7));
    const sum = (currency) => (month.filter((p) => p.currency === currency).reduce((n, p) => n + p.minor, 0) / 100).toFixed(2);
    await menu("Overview").click();
    await say("show my spending by category");
    const card = () => $('figure[aria-label^="Spending"]');
    await card().waitForDisplayed();
    await idle();
    const text = await card().getText();
    assert.match(text, /From your data/);
    assert.ok(text.includes(sum("USD")), text);
    assert.ok(text.includes(`Also ${sum("EUR")} EUR spent, not in this`), text);
    await shot("report-spending");
  });
});
