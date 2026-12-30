import { test, expect, type Page } from "@playwright/test";
import { button, choose, file, go, row, start, title } from "./finance";

const PAGES = {
  Overview: { kind: "overview" },
  Transactions: { kind: "transactions" },
  Accounts: { kind: "accounts" },
  Budgets: { kind: "budgets" },
  Import: { kind: "import" },
  "Import: Needs you": { kind: "import", tab: "todo" },
  "Import: Imported": { kind: "import", tab: "imported" },
  "everyday-august.csv": { kind: "import", statementId: 11 },
  "Categories and rules": { kind: "categories" },
  "Sort by shop": { kind: "categories", section: "shops" },
};

/** The title: without the tab. */
const heading = (name: string) => name.split(":")[0];

test("empty: every page says what it is for, and what to do", async ({ page }) => {
  await start(page, { __mockEmpty: true });
  const empty = {
    Overview: "Here you see what came in, what went out, and where it went.",
    Transactions: "Every payment from your statements, to search, sort and correct.",
    Accounts: "Your bank accounts, cards and cash, with what is in them.",
    Budgets: "Set how much you want to spend on something in a month.",
    Import: "Download a statement from your bank's website",
    "Import: Needs you": "Nothing needs you.",
    "Import: Imported": "Your statements will be listed here.",
    "Categories and rules": "No rules yet.",
    "Sort by shop": "Every payment has a category.",
  };
  for (const [name, text] of Object.entries(empty)) {
    await go(page, PAGES[name as keyof typeof PAGES]);
    await expect(title(page)).toHaveText(heading(name));
    await expect(page.getByRole("main")).toContainText(text);
  }
});

test("loading and error: the title stays, the reason is said, Try again works", async ({ page }) => {
  await start(page);
  await go(page, { kind: "settings" });
  await expect(title(page)).toHaveText("Settings");
  const answer = (how: "wait" | "fail" | "work") =>
    page.evaluate(async (how) => {
      const { commands } = (window as any).app;
      const w = window as any;
      w.__real ??= commands.finance_query;
      commands.finance_query =
        how === "work" ? w.__real
        : how === "wait" ? () => new Promise(() => {})
        : () => { throw "The disk is full."; };
    }, how);
  for (const [name, to] of Object.entries(PAGES)) {
    await answer("wait");
    await go(page, to);
    await expect(title(page), name).toHaveText(name === "everyday-august.csv" ? "Statement" : heading(name));
    // Files can be added before the rest is there.
    if (name === "Import") await expect(button(page, "Choose files")).toBeVisible();
    else await expect(page.getByRole("status", { name: "Loading" }), name).toBeVisible();
    await go(page, { kind: "settings" });
    await answer("fail");
    await go(page, to);
    await expect(page.getByRole("alert"), name).toContainText("The disk is full.");
    await answer("work");
    await button(page, "Try again").click();
    await expect(page.getByRole("alert"), name).toHaveCount(0);
    await expect(title(page)).toHaveText(heading(name));
    await go(page, { kind: "settings" });
  }
});

/** The width a page has, as beside a chat. */
const narrow = (page: Page, width: number) => page.addStyleTag({ content: `main > div { width: ${width}px !important; margin-left: 0 !important; }` });
const tooWide = (page: Page) =>
  page.getByRole("main").evaluate((main) => {
    const box = main.firstElementChild!;
    const right = box.getBoundingClientRect().right;
    // What scrolls in its own box or is hidden on purpose may be wider.
    const inner = (el: Element) => { for (let e = el.parentElement; e && e !== box; e = e.parentElement) if (getComputedStyle(e).overflowX !== "visible") return true; return false; };
    // Also text that runs out of its card, and a name with no room left.
    const cut = (el: Element) =>
      (el.matches("button, li, td, section") && getComputedStyle(el).overflowX === "visible" && getComputedStyle(el).display !== "inline" && el.scrollWidth > el.clientWidth + 1) ||
      (el.matches("[data-name]") && el.clientWidth < 40);
    return [...box.querySelectorAll("*")].filter((el) => el.getBoundingClientRect().width && (cut(el) || (el.getBoundingClientRect().right > right + 1 && !inner(el)))).slice(0, 5).map((el) => `${el.closest("section, header")?.getAttribute("aria-label")}: ${el.outerHTML.slice(0, 160)}`);
  });

for (const scheme of ["light", "dark"] as const) {
  test(`nothing is wider than its page, also at 360 px and with very long names (${scheme})`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await start(page);
    await page.evaluate(async () => {
      const { ipc } = (window as any).app;
      const long = "A very long name that never ends ".repeat(4).trim();
      const word = "Donaudampfschifffahrtsgesellschaftskapitaensmuetze".repeat(2);
      await ipc.financeAction("save_account", { id: 1, name: word, type: "checking", currency: "USD" });
      await ipc.financeAction("save_category", { id: 1, name: word });
      await ipc.financeAction("update_transaction", { id: 56, set: { name: word, note: long } });
      await ipc.financeAction("update_transaction", { id: 55, set: { name: long, amount: 123456789.12 } });
    });
    for (const [width, box] of [[900], [1100], [1440], [900, 360], [900, 412]]) {
      await page.setViewportSize({ width, height: 700 });
      const style = box ? await narrow(page, box) : undefined;
      for (const [name, to] of Object.entries(PAGES)) {
        await go(page, to);
        await expect(title(page)).toHaveText(heading(name));
        await expect(page.getByRole("status", { name: "Loading" })).toHaveCount(0);
        expect.soft(await tooWide(page), `${name} at ${box ?? width}`).toEqual([]);
      }
      await style?.evaluate((el) => (el as Element).remove());
    }
  });
}

test("only the content scrolls: title, main button, filters, tabs and the menu of Settings stay", async ({ page }) => {
  await start(page);
  const main = page.getByRole("main");
  const stays = {
    Overview: [PAGES.Overview, [button(page, "Import a statement"), button(page, "Hide amounts")]],
    Accounts: [PAGES.Accounts, [button(page, "Add an account")]],
    Budgets: [PAGES.Budgets, [button(page, "Add a budget")]],
    Import: [PAGES["Import: Needs you"], [button(main, /^Add files/), button(main, /^Imported/)]],
    "everyday-august.csv": [PAGES["everyday-august.csv"], [button(page, "Add anyway…"), button(page, "Discard statement…")]],
    "Categories and rules": [PAGES["Categories and rules"], [button(page, "Add a category")]],
    Settings: [{ kind: "settings", section: "data" }, [button(main, "General"), button(main, "About")]],
  } as const;
  const end = () => main.evaluate((el) => {
    const page = el.querySelector("[class*='max-w-2xl']") ?? el.firstElementChild!;
    // The one of the page before is still there.
    el.querySelector(".more")?.remove();
    page.append(Object.assign(document.createElement("div"), { className: "more", style: "height: 900px" }));
    return new Promise((done) => requestAnimationFrame(() => ((el.scrollTop = el.scrollHeight), requestAnimationFrame(() => done(el.scrollTop)))));
  });
  for (const [width, box] of [[1440], [900], [900, 360]]) {
    await page.setViewportSize({ width, height: 900 });
    const style = box ? await narrow(page, box) : undefined;
    for (const [name, [to, all]] of Object.entries(stays)) {
      await go(page, to);
      await expect(all[0], name).toBeVisible();
      expect(await end()).toBeGreaterThan(300);
      for (const one of [title(page), ...all]) await expect(one, `${name} at ${box ?? width}`).toBeInViewport({ ratio: 1 });
    }
    await style?.evaluate((el) => (el as Element).remove());
  }
  // A low window: the title makes room, the tabs and what finishes a job don't.
  await page.setViewportSize({ width: 1000, height: 300 });
  for (const name of ["Import", "everyday-august.csv"] as const) {
    await go(page, stays[name][0]);
    await expect(stays[name][1][0]).toBeVisible();
    await end();
    await expect(title(page)).not.toBeInViewport();
    for (const one of stays[name][1]) await expect(one).toBeInViewport({ ratio: 1 });
  }
});

test("another filter or section starts at the top, and nothing focused hides behind the header", async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 700 });
  await start(page);
  const main = page.getByRole("main");
  await go(page, { kind: "transactions" });
  await expect(row(page, "HARBOR DENTAL")).toBeVisible();
  const list = page.locator("[data-fill]");
  await list.evaluate((el) => (el.scrollTop = 900));
  const box = page.getByRole("checkbox", { name: /^Select (?!all)/ }).nth(3);
  await box.focus();
  await expect(box).toBeFocused();
  const names = (await page.getByRole("columnheader", { name: "Name" }).boundingBox())!;
  expect((await box.boundingBox())!.y).toBeGreaterThan(names.y + names.height);
  await list.evaluate((el) => (el.scrollTop = 900));
  await page.getByRole("searchbox").fill("e");
  await expect.poll(() => list.evaluate((el) => el.scrollTop)).toBe(0);
  await go(page, { kind: "settings", section: "data" });
  await expect(button(page, "Back up…")).toBeVisible();
  await main.evaluate((el) => (el.scrollTop = 400));
  await button(main, "Money").click();
  await expect.poll(() => main.evaluate((el) => el.scrollTop)).toBe(0);
});

test("the column names of a statement stay above its payments", async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 500 });
  await start(page);
  await go(page, PAGES["everyday-august.csv"]);
  await expect(page.getByRole("columnheader", { name: "Payment" })).toBeVisible();
  const head = page.getByRole("columnheader", { name: "Amount" });
  const third = page.getByRole("row").nth(3);
  // Room below, so that the third payment can go to the top.
  await page.getByRole("main").evaluate((el) => {
    el.firstElementChild!.append(Object.assign(document.createElement("div"), { style: "height: 900px" }));
    el.scrollTop += el.querySelectorAll("tbody tr")[2].getBoundingClientRect().bottom - 90;
  });
  await expect.poll(async () => (await third.boundingBox())!.y).toBeLessThan(200);
  // The names stay below the page header, whose height is known only once the window has been drawn.
  await expect.poll(() => head.evaluate((el) => { const r = el.getBoundingClientRect(); return el.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)); })).toBe(true);
});

// WebKit in the test stops only at fields with Tab unless Option is held, as Safari does.
test("in the smallest window nothing with the focus is covered, and ⌘F shows the search", async ({ page, browserName }) => {
  const back = browserName === "webkit" ? "Alt+Shift+Tab" : "Shift+Tab";
  await page.setViewportSize({ width: 900, height: 600 });
  await start(page);
  const main = page.getByRole("main");
  for (const to of [{ kind: "settings", section: "data" }, { kind: "transactions" }]) {
    await go(page, to);
    await expect(to.kind === "settings" ? button(page, "Delete everything…") : row(page, "HARBOR DENTAL")).toBeVisible();
    await main.evaluate((el) => (el.scrollTop = el.scrollHeight));
    await main.locator("button:visible, input:visible").last().focus();
    for (let i = 0; i < 25; i++) {
      await page.keyboard.press(back);
      const over = await page.evaluate(() => {
        const e = document.activeElement!;
        const { x, y, width, height } = e.getBoundingClientRect();
        const top = document.elementFromPoint(x + width / 2, y + height / 2);
        return top && (e.contains(top) || top.contains(e) || top.closest("label")?.contains(e)) ? "" : e.outerHTML.slice(0, 120);
      });
      expect(over, `${to.kind}, step ${i}`).toBe("");
    }
  }
  await button(page, "Filter").click();
  await main.evaluate((el) => (el.scrollTop = 900));
  await page.keyboard.press("ControlOrMeta+f");
  await expect(page.getByRole("searchbox")).toBeFocused();
  await expect(page.getByRole("searchbox")).toBeInViewport({ ratio: 1 });
});

/**
 * The dialog library listens for a click outside only a moment after a panel opens. This keeps
 * that moment waiting until the returned function runs, so a panel can be left before it.
 */
async function holdBackListening(page: Page) {
  await page.evaluate(() => {
    const real = window.setTimeout;
    const held: (() => void)[] = [];
    window.setTimeout = ((run: () => void, ms?: number) => (ms === 1 ? held.push(run) : real(run, ms))) as typeof setTimeout;
    (window as any).__listen = () => {
      window.setTimeout = real;
      held.forEach((run) => run());
      return held.length;
    };
  });
  return () => page.evaluate(() => (window as any).__listen() as number);
}
/** Later than the library's own wait after a click. */
const settled = (page: Page) => page.evaluate(() => new Promise((done) => setTimeout(done, 100)));

test("a panel that was left right after it opened never asks again", async ({ page }) => {
  await start(page);
  await go(page, { kind: "transactions" });
  const listen = await holdBackListening(page);
  await button(page, "Add a payment").click();
  await page.getByRole("dialog").getByLabel("Name", { exact: true }).fill("Half a payment");
  await go(page, { kind: "settings" });
  await expect(title(page)).toHaveText("Settings");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(await listen()).toBeGreaterThan(0);
  await title(page).click();
  await settled(page);
  await expect(page.getByRole("dialog")).toHaveCount(0);

  // An open panel still asks, and the draft is there.
  await go(page, { kind: "transactions" });
  await button(page, "Add a payment").click();
  const name = page.getByRole("dialog").getByLabel("Name", { exact: true });
  await expect(name).toHaveValue("Half a payment");
  await settled(page);
  await page.mouse.click(10, 10);
  await expect(page.getByRole("dialog", { name: "Discard changes?" })).toBeVisible();
  await button(page, "Keep editing").click();
  await expect(name).toHaveValue("Half a payment");
});

test("the question about a panel goes when the panel goes", async ({ page }) => {
  await start(page);
  await go(page, { kind: "transactions" });
  await button(page, "Add a payment").click();
  await page.getByRole("dialog").getByLabel("Name", { exact: true }).fill("Half a payment");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: "Discard changes?" })).toBeVisible();
  await go(page, { kind: "settings" });
  await expect(title(page)).toHaveText("Settings");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await go(page, { kind: "transactions" });
  await button(page, "Add a payment").click();
  await expect(page.getByRole("dialog").getByLabel("Name", { exact: true })).toHaveValue("Half a payment");
});

test("typed text survives another page", async ({ page }) => {
  await start(page);
  const leave = async (to: object) => {
    await go(page, { kind: "settings" });
    await expect(title(page)).toHaveText("Settings");
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await go(page, to);
  };
  await go(page, { kind: "transactions" });
  await button(page, "Add a payment").click();
  await page.getByRole("dialog").getByLabel("Name", { exact: true }).fill("Half a payment");
  await leave({ kind: "transactions" });
  await button(page, "Add a payment").click();
  await expect(page.getByRole("dialog").getByLabel("Name", { exact: true })).toHaveValue("Half a payment");

  await leave({ kind: "accounts" });
  await button(page, "Add an account").click();
  await page.getByRole("dialog").getByLabel("Name", { exact: true }).fill("Half an account");
  await leave({ kind: "accounts" });
  await button(page, "Add an account").click();
  await expect(page.getByRole("dialog").getByLabel("Name", { exact: true })).toHaveValue("Half an account");
  // Discarded: the next one is empty.
  await button(page.getByRole("dialog"), "Cancel").click();
  await button(page, "Discard").click();
  await button(page, "Add an account").click();
  await expect(page.getByRole("dialog").getByLabel("Name", { exact: true })).toHaveValue("");
  await leave({ kind: "import" });
  await choose(page, "nobalance.csv");
  await file(page, "nobalance.csv").getByRole("combobox").selectOption({ label: "Everyday (USD)" });
  await button(page, "Continue").click();
  await page.getByLabel("Start balance").fill("1000");
  await leave({ kind: "import" });
  await expect(page.getByLabel("Start balance")).toHaveValue("1000");
});

test("back brings the filter and the place in the list", async ({ page }) => {
  // Before the field has the focus: WebKit scrolls to it when the window changes its size.
  await page.setViewportSize({ width: 1000, height: 420 });
  await start(page);
  await go(page, { kind: "transactions" });
  await page.getByRole("searchbox").fill("green");
  await expect(page.getByText("9 payments", { exact: true })).toBeVisible();
  const list = page.locator("[data-fill]");
  await list.evaluate((el) => (el.scrollTop = 100));
  await go(page, { kind: "budgets" });
  await expect(title(page)).toHaveText("Budgets");
  await page.keyboard.press("ControlOrMeta+[");
  await expect(page.getByRole("searchbox")).toHaveValue("green");
  await expect.poll(() => list.evaluate((el) => el.scrollTop)).toBe(100);
});

// WebKit in the test stops only at fields with Tab unless Option is held, as Safari does.
test("by keyboard only: a category, a payment and a deletion", async ({ page, browserName }) => {
  const tab = browserName === "webkit" ? "Alt+Tab" : "Tab";
  await start(page);
  await page.keyboard.press("ControlOrMeta+2");
  await expect(row(page, "HARBOR DENTAL")).toBeVisible();
  await page.keyboard.press("ControlOrMeta+f");
  await expect(page.getByRole("searchbox")).toBeFocused();
  await page.keyboard.type("dental");
  await expect(page.getByText("1 payment", { exact: true })).toBeVisible();
  const name = button(page, "HARBOR DENTAL");
  for (let i = 0; i < 30 && !(await name.evaluate((el) => el === document.activeElement)); i++) await page.keyboard.press(tab);
  await expect(name).toBeFocused();
  await page.keyboard.press("Enter");
  const sheet = page.getByRole("dialog", { name: "Payment" });
  await expect(sheet).toBeVisible();
  await sheet.getByLabel("Note").focus();
  await page.keyboard.type(" at noon");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: "Discard changes?" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(sheet).toBeVisible();
  await sheet.getByLabel("Name", { exact: true }).focus();
  await page.keyboard.press("Enter");
  await expect(sheet).toHaveCount(0);
  await expect(name).toBeFocused();
  await expect(row(page, "HARBOR DENTAL")).toContainText("at noon");
  await page.keyboard.press("ControlOrMeta+z");
  await expect(row(page, "HARBOR DENTAL")).not.toContainText("at noon");
});

test("the words are plain, and nothing points to an assistant", async ({ page }) => {
  await start(page);
  for (const [name, to] of Object.entries(PAGES)) {
    await go(page, to);
    await expect(title(page)).toHaveText(heading(name));
    await expect(page.getByRole("status", { name: "Loading" })).toHaveCount(0);
    await expect(page.getByRole("main")).not.toContainText(/\b(AI|ask|chat|assistant|auto-categorize|null|undefined|NaN|transaction|parse|anchor|verified|held|recurring)\b/i);
  }
});
