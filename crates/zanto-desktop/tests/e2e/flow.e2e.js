// @ts-nocheck: the globals of WebdriverIO have no types without another package.
// The joined flow of the forms: the real window, Rust code and database, with a scripted model.
import assert from "node:assert/strict";
import { button, changes, choose, field, idle, lines, menu, payments, query, question, said, say, setUp, shot, stop, today } from "./app.js";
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
});
