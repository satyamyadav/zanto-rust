// @ts-nocheck: the globals of WebdriverIO have no types without another package.
// The joined flow of the forms: the real window, Rust code and database, with a scripted model.
import assert from "node:assert/strict";
import { button, changes, choose, field, idle, lines, menu, payments, question, say, setUp, shot, stop } from "./app.js";

const tea = { name: "tea", account: "Travel", currency: "EUR", direction: "out", minor: 460, transfer: 0 };
const coffee = { name: "coffee", account: "Everyday", currency: "USD", direction: "out", minor: 500, transfer: 0 };
const moved = [
  { account: "Everyday", currency: "USD", direction: "out", minor: 10000, transfer: 1 },
  { account: "Travel", currency: "EUR", direction: "in", minor: 9000, transfer: 1 },
];
const title = () => question().$("p");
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
    assert.ok((await lines(title())).includes("You wrote dollars."));
    assert.deepEqual(payments(), []);
    await shot("tea-yes-or-no");

    await button("Add", question()).click();
    await idle();
    await (await first(changes("tea"))).waitForDisplayed();
    assert.deepEqual(payments(), [tea]);
    await shot("tea-saved");
  });

  it("2. saves dollars into the dollar account without asking, and Undo takes it back", async () => {
    await say("I spent 5 dollars on coffee from Everyday");
    await browser.waitUntil(async () => (await changes("coffee")).length === 1);
    await idle();
    assert.equal(await question().isExisting(), false);
    assert.deepEqual(payments(), [tea, coffee]);
    await shot("coffee-saved-without-question");

    const card = await first(changes("coffee"));
    await button("Undo", card).click();
    await card.$("span=Undone").waitForDisplayed();
    assert.deepEqual(payments(), [tea]);
    await shot("coffee-undone");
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
    assert.deepEqual(payments().slice(1).map(({ name, ...rest }) => rest), moved);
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
      await shot(`lunch-after-${how.toLowerCase()}`);
    });
  }

  it("5. shows on the Transactions page what the database holds", async () => {
    await menu("Transactions").click();
    await $("h1=Transactions").waitForDisplayed();
    const rows = () => $$('table[aria-label="Payments"] tbody tr[role="row"] td:first-child');
    await browser.waitUntil(async () => (await rows()).length === payments().length);
    await shot("transactions");
    const shown = await browser.execute(() =>
      [...document.querySelectorAll('table[aria-label="Payments"] tbody tr')]
        .map((row) => [...row.querySelectorAll("td")].map((cell) => cell.textContent.trim()))
        .filter((cells) => cells.length)
        .map((cells) => ({ name: cells[1], account: cells[3], amount: cells[4] })),
    );
    const held = payments().map((p) => ({
      ...p,
      amount: `${p.direction === "in" ? "+" : "−"}${(p.minor / 100).toFixed(2)} ${p.currency}`,
    }));
    const key = (row) => `${row.account} ${row.amount.replace(/\s/g, " ")}`;
    assert.deepEqual(shown.map(key).sort(), held.map(key).sort());
    // A transfer has no name of its own: the page words it. The one payment has.
    assert.ok(shown.some((row) => row.account === "Travel" && row.name.startsWith(tea.name)));
  });
});
