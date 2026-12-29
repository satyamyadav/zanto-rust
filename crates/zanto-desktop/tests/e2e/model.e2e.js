// @ts-nocheck: the globals of WebdriverIO have no types without another package.
// The sentences of the flow against a real local model. It records what happened per sentence
// (pictures, model-run.log) and fails only if the app or the test itself breaks.
import { appendFileSync } from "node:fs";
import { join } from "node:path";
import { button, changes, choose, field, lines, payments, question, say, setUp, shot, stop } from "./app.js";

const log = (text) => {
  appendFileSync(join(process.env.E2E_EVIDENCE, "model-run.log"), `${text}\n`);
  console.log(text);
};

/** Waits until zanto asks something new or the answer is over. True: there is a question. */
async function next(before) {
  await browser.waitUntil(async () => {
    if (await question().isExisting()) return (await question().getText()) !== before;
    return !(await stop().isExisting());
  });
  return question().isExisting();
}

/** What a user would do with each question: answer it for the flow, or Skip or Stop. */
async function answer(plan) {
  if (plan.skip) return button("Skip", question()).click();
  if (plan.stop) return stop().click();
  if (await button("Add", question()).isExisting()) return button("Add", question()).click();
  if (!(await button("Send", question()).isExisting())) return stop().click();
  for (const [label, value] of Object.entries(plan.fill)) {
    const at = field(question(), label);
    if (!(await at.isExisting())) continue;
    if ((await at.getTagName()) === "select") await choose(at, value);
    else if (!(await at.getValue())) await at.setValue(value);
  }
  return button("Send", question()).click();
}

async function sentence(number, text, plan) {
  const before = payments();
  const start = Date.now();
  log(`\n## ${number}. "${text}"`);
  await say(text);
  // The answer has begun.
  await stop().waitForExist({ timeout: 10_000 }).catch(() => log("(no Stop button seen)"));
  let last = "";
  let asked = 0;
  while ((await next(last)) && asked < 4) {
    last = await question().getText();
    log(`asked: ${JSON.stringify(await lines(question()))}`);
    const values = await browser.execute(() =>
      [...document.querySelectorAll('form[aria-label="Question from the assistant"] label')]
        .map((l) => [l.querySelector("span").textContent, l.querySelector("input, select").value]));
    if (values.length) log(`fields: ${JSON.stringify(values)}`);
    await shot(`model-${number}-asked-${++asked}`);
    await answer(plan);
  }
  if (await question().isExisting()) await stop().click();
  await stop().waitForExist({ reverse: true });
  await shot(`model-${number}-end`);
  if (plan.undo && (await changes(plan.undo)).length) {
    const card = (await changes(plan.undo))[0];
    await button("Undo", card).click();
    await card.$("span=Undone").waitForDisplayed();
    log("Undo clicked");
    await shot(`model-${number}-undone`);
  }
  log(`chat ends with: ${JSON.stringify((await $('[aria-label="Chat"]').getProperty("innerText")).slice(-400))}`);
  log(`seconds: ${Math.round((Date.now() - start) / 1000)}`);
  log(`payments before: ${JSON.stringify(before)}`);
  log(`payments after: ${JSON.stringify(payments())}`);
}

describe(`the flow's sentences with ${process.env.E2E_MODEL}`, () => {
  before(setUp);
  it("1. tea", () => sentence("1", "I spent 5 dollars on tea", { fill: { Account: "Travel", Amount: "4.60" } }));
  it("2. coffee", () => sentence("2", "I spent 5 dollars on coffee from Everyday", { fill: { Account: "Everyday" }, undo: "coffee" }));
  it("3. transfer", () => sentence("3", "move 100 dollars from Everyday to Travel", { fill: { From: "Everyday", To: "Travel", "Amount that arrives": "90" } }));
  it("4a. lunch, Skip", () => sentence("4a", "I spent 7 euros on lunch", { skip: true }));
  it("4b. lunch, Stop", () => sentence("4b", "I spent 7 euros on lunch", { stop: true }));
});
