// @ts-nocheck: the globals of WebdriverIO have no types without another package.
// What a user does in zanto, and a read-only look into its database.
import assert from "node:assert/strict";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";

const { E2E_EVIDENCE, ZANTO_HOME } = process.env;

let pictures = 0;
/** One numbered picture of the window, after things have stopped moving. */
export async function shot(name) {
  await browser.pause(300);
  const number = String(++pictures).padStart(2, "0");
  await browser.saveScreenshot(join(E2E_EVIDENCE, `${number}-${name}.png`));
}

export function query(sql) {
  const db = new DatabaseSync(join(ZANTO_HOME, "zanto.db"), { readOnly: true });
  try {
    return db.prepare(sql).all().map((row) => ({ ...row }));
  } finally {
    db.close();
  }
}

/** What counts as saved (deleted payments don't), oldest first. Amounts in cents. */
export const payments = () =>
  query(`SELECT t.merchant AS name, a.name AS account, a.currency, t.direction, t.amount_minor AS minor,
           t.transaction_date AS date,
           t.transfer_id IS NOT NULL AS transfer
         FROM fin_ledger t JOIN fin_accounts a ON a.id = t.account_id ORDER BY t.id`);

const now = new Date();
/** The day here, as zanto saves it. */
export const today = [now.getFullYear(), now.getMonth() + 1, now.getDate()].map((n) => String(n).padStart(2, "0")).join("-");

export const main = () => $("main");
export const button = (name, scope = browser) => scope.$(`button=${name}`);
export const menu = (name) => $(`nav[aria-label="Main menu"] button[aria-label="${name}"]`);
/** The field or list under a label. */
export const field = (scope, label) =>
  scope.$(`.//label[span[normalize-space()="${label}" or normalize-space()="${label} (optional)"]]//*[self::input or self::select]`);

/**
 * Chooses from a list, by the value or the words of an entry. A stand-in: the WebDriver plugin
 * can't open a native list, and its click on an entry does nothing without saying so.
 */
export async function choose(list, wanted) {
  await browser.execute(
    (select, wanted) => {
      const option = [...select.options].find((o) => o.value === wanted || o.textContent.trim() === wanted);
      if (select.disabled || !option) throw new Error(`"${wanted}" can't be chosen`);
      option.selected = true;
      select.dispatchEvent(new Event("input", { bubbles: true }));
      select.dispatchEvent(new Event("change", { bubbles: true }));
    },
    await list,
    wanted,
  );
}

/** Puts a value into a field as typing would, and leaves it. For day fields and fields that save on leaving. */
export async function put(input, value) {
  await browser.execute(
    (input, value) => {
      input.value = value;
      input.dispatchEvent(new Event("input", { bubbles: true }));
      input.dispatchEvent(new Event("change", { bubbles: true }));
    },
    await input,
    value,
  );
}

export const question = () => $('form[aria-label="Question from the assistant"]');
export const stop = () => $('button[aria-label="Stop"]');
export async function say(text) {
  await $('textarea[aria-label="Message"]').setValue(text);
  await $('button[aria-label="Send"]').click();
}
/** The answer is over: nothing left to stop. */
export const idle = () => stop().waitForExist({ reverse: true });
/** The text as laid out, with its line breaks. */
export const lines = async (element) => (await element.getText()).split("\n");
/** What a change card says. */
export const said = async (words) => (await changes(words))[0].$("span").getText();
/** The change cards (a line with Undo) that have `words`. */
export const changes = (words) => $$(`//div[span[contains(., "${words}")]][button[normalize-space()="Undo"] or span[.="Undone"]]`);

/** Two accounts and the main currency, as a new user sets them up. */
export async function setUp() {
  await $("h1=Welcome to zanto").waitForDisplayed();
  await shot("first-start");
  await choose(field(main(), "Currency"), "USD");
  await button("Continue").click();
  await field(main(), "Name").setValue("Everyday");
  await button("Continue").click();
  await button("I'll type payments myself").click();
  await button("See your overview").click();
  await menu("Accounts").click();
  await button("Add an account").click();
  const sheet = $('[role="dialog"]');
  await field(sheet, "Name").setValue("Travel");
  await choose(field(sheet, "Currency"), "EUR");
  await shot("add-the-second-account");
  await button("Add", sheet).click();
  await sheet.waitForExist({ reverse: true });
  await $("h3=Travel").waitForDisplayed();
  await shot("two-accounts");
  assert.deepEqual(query("SELECT name, currency FROM fin_accounts ORDER BY id"), [
    { name: "Everyday", currency: "USD" },
    { name: "Travel", currency: "EUR" },
  ]);
  assert.deepEqual(query("SELECT currency FROM fin_profile"), [{ currency: "USD" }]);
}
