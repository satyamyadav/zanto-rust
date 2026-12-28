import { test, expect, type Page } from "@playwright/test";

const start = (page: Page, state: object) => page.addInitScript((s) => Object.assign(window, { __mockStart: s }), state);
const button = (page: Page, name: string | RegExp) => page.getByRole("button", { name, exact: typeof name === "string" });
const group = (page: Page, name: string) => page.getByRole("radiogroup", { name });
const saved = (page: Page) => page.locator("main").getByText("Saved", { exact: true });
const dialog = (page: Page) => page.getByRole("dialog");

async function open(page: Page, section = "General") {
  await page.goto("/");
  await page.getByRole("navigation", { name: "Main menu" }).getByRole("button", { name: /^Settings/ }).click();
  await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: section }).click();
}

type Answer = { answer?: unknown; error?: string; never?: boolean };
/** Another answer of Rust. The calls are in `calls`. */
const set = (page: Page, command: string, with_: Answer) =>
  page.evaluate(
    async ([command, w]) => {
      const { commands } = await import(/* @vite-ignore */ "/src/lib/mock/core.ts" as string);
      const seen = ((window as any).calls ??= []);
      commands[command] = (args: object) => {
        seen.push([command, args]);
        if (w.never) return new Promise(() => {});
        if (w.error) throw w.error;
        return w.answer ?? null;
      };
    },
    [command, with_] as const,
  );
const calls = (page: Page) => page.evaluate(() => (window as any).calls ?? []);
const ask = (page: Page, what: string, ...args: unknown[]) =>
  page.evaluate(
    async ([what, args]) => {
      const { ipc } = await import(/* @vite-ignore */ "/src/lib/ipc.ts" as string);
      return ipc[what as string](...(args as unknown[]));
    },
    [what, args],
  );

// ── General ──

test("the look changes at once, by keyboard, and is saved", async ({ page }) => {
  await open(page);
  const html = page.locator("html");
  await group(page, "Appearance").getByRole("radio", { name: "Same as system" }).focus();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  await expect(group(page, "Appearance").getByRole("radio", { name: "Dark" })).toBeChecked();
  await expect(html).toHaveClass(/dark/);
  await expect(saved(page)).toBeVisible();
  await group(page, "Size").getByRole("radio", { name: "Large" }).click();
  await expect(html).toHaveAttribute("data-density", "relaxed");
  expect(await ask(page, "getSettings")).toMatchObject({ theme: "dark", density: "relaxed" });
  // "Saved" goes away again.
  await expect(saved(page)).toHaveCount(0);
});

test("if a choice can't be saved, the old one stays and the reason is shown", async ({ page }) => {
  await open(page);
  await set(page, "set_look", { error: "The settings could not be saved: the disk is full" });
  await group(page, "Appearance").getByRole("radio", { name: "Dark" }).click();
  await expect(page.getByRole("alert")).toContainText("the disk is full");
  await expect(group(page, "Appearance").getByRole("radio", { name: "Same as system" })).toBeChecked();
  await expect(page.locator("html")).not.toHaveClass(/dark/);
});

test("a look chosen before there was a settings file is taken over once", async ({ page }) => {
  await page.addInitScript(() => {
    if (localStorage.getItem("test-began")) return;
    localStorage.setItem("test-began", "1");
    localStorage.setItem("mode-watcher-mode", "dark");
    localStorage.setItem("zanto-density", "compact");
  });
  await page.goto("/");
  const html = page.locator("html");
  await expect(html).toHaveAttribute("data-density", "compact");
  await expect(html).toHaveClass(/dark/);
  expect(await ask(page, "getSettings")).toMatchObject({ theme: "dark", density: "compact" });
  // The mock forgets everything: now only its answer counts.
  await page.reload();
  await expect(html).toHaveAttribute("data-density", "normal");
  await expect(html).not.toHaveClass(/dark/);
});

test("an old look stays, and waits, while the settings file is damaged", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("zanto-density", "compact"));
  await page.route("**/mock/core.ts*", async (route) => {
    const answer = await route.fetch();
    await route.fulfill({ response: answer, body: `${await answer.text()}\ncommands.set_look = () => { throw "damaged"; };` });
  });
  await page.goto("/");
  await expect(page.locator("html")).toHaveAttribute("data-density", "compact");
  expect(await page.evaluate(() => localStorage.getItem("zanto-look-moved"))).toBeNull();
});

// ── The settings file ──

test("a damaged settings file: nothing can be changed until starting fresh", async ({ page }) => {
  await start(page, { settings: "damaged" });
  await open(page);
  await expect(page.getByRole("alert")).toContainText("is damaged");
  await expect(group(page, "Appearance").getByRole("radio", { name: "Dark" })).toBeDisabled();
  await set(page, "show_in_finder", {});
  await button(page, "Show file").click();
  expect(await calls(page)).toEqual([["show_in_finder", { path: "/mock/settings.json" }]]);
  await button(page, "Start fresh").click();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(group(page, "Appearance").getByRole("radio", { name: "Dark" })).toBeEnabled();
  await expect(page.getByRole("heading", { level: 1 })).toBeFocused();
});

test("settings of a newer zanto lead to the update", async ({ page }) => {
  await start(page, { settings: "newer" });
  await open(page, "Data");
  await expect(page.getByRole("switch", { name: "Remind me" })).toBeDisabled();
  await button(page, "Go to updates").click();
  await expect(button(page, "Check for updates")).toBeVisible();
});

// ── Money ──

test("another main currency asks first, and removes the income", async ({ page }) => {
  await open(page, "Money");
  const currency = page.getByRole("combobox", { name: "Main currency" });
  const income = page.getByRole("textbox", { name: "Monthly income" });
  await expect(currency).toHaveValue("USD");
  await expect(income).toHaveValue("2,600.00");
  await currency.selectOption("EUR");
  await expect(dialog(page)).toContainText("exchange rates you typed will be removed");
  await button(page, "Cancel").click();
  await expect(currency).toHaveValue("USD");
  expect(await ask(page, "financeQuery", "money_settings")).toEqual({ currency: "USD", monthlyIncome: 2600 });
  await currency.selectOption("EUR");
  await button(page, "Change to EUR").click();
  await expect(currency).toHaveValue("EUR");
  await expect(income).toHaveValue("");
  await expect(saved(page)).toBeVisible();
});

test("the income is saved when it is typed, and can be removed", async ({ page }) => {
  await open(page, "Money");
  const income = page.getByRole("textbox", { name: "Monthly income" });
  const stored = async () => ((await ask(page, "financeQuery", "money_settings")) as any).monthlyIncome;
  await income.fill("3 100,50");
  await income.press("Enter");
  await expect(income).toHaveValue("3,100.50");
  expect(await stored()).toBe(3100.5);
  await income.fill("a lot");
  await income.blur();
  await expect(page.getByRole("alert")).toHaveText("Type an amount like 2,600.00");
  await expect(income).toHaveAttribute("aria-invalid", "true");
  expect(await stored()).toBe(3100.5);
  // It waits for the user, also on another page.
  await page.keyboard.press("ControlOrMeta+2");
  await page.keyboard.press("ControlOrMeta+[");
  await expect(income).toHaveValue("a lot");
  await income.fill("");
  await income.blur();
  await expect.poll(stored).toBeNull();
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("an income typed while the last one is saved isn't lost", async ({ page }) => {
  await open(page, "Money");
  const income = page.getByRole("textbox", { name: "Monthly income" });
  await page.evaluate(async () => {
    const { commands } = await import(/* @vite-ignore */ "/src/lib/mock/core.ts" as string);
    const save = commands.finance_action;
    const seen: unknown[] = ((window as any).calls = []);
    commands.finance_action = async (args: any) => {
      seen.push(args.args.monthlyIncome);
      await new Promise((go) => ((window as any).go = go));
      return save(args);
    };
  });
  const go = () => page.evaluate(() => (window as any).go());
  await income.fill("3000");
  await income.press("Enter");
  // Enter also reports a change: saved once.
  expect(await calls(page)).toEqual([3000]);
  await income.fill("4000");
  await go();
  await expect(saved(page)).toBeVisible();
  await expect(income).toHaveValue("4000");
  await income.press("Enter");
  expect(await calls(page)).toEqual([3000, 4000]);
  await go();
  await expect(income).toHaveValue("4,000.00");
});

test("typed amounts are read as people write them", async ({ page }) => {
  await page.goto("/");
  const read = (list: (string | number)[][]) =>
    page.evaluate(async (list) => {
      const { readAmount } = await import(/* @vite-ignore */ "/src/lib/pages/settings/Money.svelte" as string);
      return list.map(([text, currency]) => readAmount(text, currency));
    }, list);
  const good: [string, string, number][] = [
    ["2600", "USD", 2600],
    ["2,600", "USD", 2600],
    ["2.600", "EUR", 2600],
    ["2.600,5", "EUR", 2600.5],
    ["1,234,567.89", "USD", 1234567.89],
    ["2 600,50", "EUR", 2600.5],
    ["2’600.50", "CHF", 2600.5],
    ["260,000", "JPY", 260000],
    ["1,234", "KWD", 1234],
    ["1234.567", "KWD", 1234.567],
  ];
  expect(await read(good)).toEqual(good.map(([, , amount]) => amount));
  const bad = ["", "0", "-5", "12.345,678", "1,23,4", "2.600.5", "5 EUR", "1e5"].map((text) => [text, "EUR"]);
  expect(await read([...bad, ["2600.5", "JPY"]])).toEqual(Array(9).fill(null));
});

test("Categories open from here, and back leads here", async ({ page }) => {
  await open(page, "Money");
  await button(page, "Open categories").click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Categories and rules");
  await page.keyboard.press("ControlOrMeta+[");
  await expect(button(page, "Open categories")).toBeVisible();
});

test("without a currency the income waits", async ({ page }) => {
  await page.addInitScript(() => Object.assign(window, { __mockEmpty: true }));
  await open(page, "Money");
  await expect(page.getByRole("textbox")).toHaveCount(0);
  // Nothing to lose: no question.
  await page.getByRole("combobox", { name: "Main currency" }).selectOption("INR");
  await expect(page.getByRole("textbox", { name: "Monthly income" })).toBeVisible();
});

// ── Data ──

test("a backup says where it is, and when it was made", async ({ page }) => {
  await open(page, "Data");
  await expect(page.getByText("No backup yet")).toBeVisible();
  await button(page, "Back up…").click();
  await expect(page.getByText("Last backup: 20 Dec 2026")).toBeVisible();
  await expect(page.getByRole("heading", { name: "Your backup is saved" })).toBeVisible();
  await expect(page.getByText("/mock/zanto-2026-12-20.zantobackup")).toBeVisible();
  await set(page, "show_in_finder", {});
  await button(page, "Show in Finder").first().click();
  expect(await calls(page)).toEqual([["show_in_finder", { path: "/mock/zanto-2026-12-20.zantobackup" }]]);
  await page.getByRole("switch", { name: "Remind me" }).click();
  await expect(page.getByRole("switch", { name: "Remind me" })).not.toBeChecked();
  expect(await ask(page, "getSettings")).toMatchObject({ remindBackup: false });
});

test("a backup that was cancelled or failed isn't called saved", async ({ page }) => {
  await open(page, "Data");
  await set(page, "make_backup", { answer: null });
  await button(page, "Back up…").click();
  await expect(button(page, "Back up…")).toBeEnabled();
  await expect(page.getByText("Your backup is saved")).toHaveCount(0);
  await expect(saved(page)).toHaveCount(0);
  await set(page, "make_backup", { error: "The backup was not saved. There isn't enough room." });
  await button(page, "Back up…").click();
  await expect(page.getByRole("alert")).toContainText("There isn't enough room.");
  await expect(page.getByText("No backup yet")).toBeVisible();
});

test("while the file dialog is open, no second one can be asked for", async ({ page }) => {
  await open(page, "Data");
  await set(page, "make_backup", { never: true });
  await button(page, "Back up…").click();
  await expect(button(page, "Backing up…")).toBeDisabled();
  await expect(button(page, "Restore…")).toBeDisabled();
  await expect(button(page, "Delete everything…")).toBeDisabled();
});

test("a restore shows what is in the backup and wants the word, by keyboard", async ({ page, browserName }) => {
  await open(page, "Data");
  await set(page, "restore_backup", {});
  await button(page, "Restore…").focus();
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toContainText("Restore the backup of 1 Dec 2026?");
  await expect(dialog(page)).toContainText("3 accounts and 1,204 transactions");
  await expect(dialog(page).getByRole("textbox")).toBeFocused();
  await expect(button(page, "Restore")).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  expect(await calls(page)).toEqual([]);

  await button(page, "Restore…").click();
  await page.keyboard.type("restore");
  // Safari skips buttons with Tab alone; the app window doesn't.
  const tab = browserName === "webkit" ? "Alt+Tab" : "Tab";
  await page.keyboard.press(tab);
  await page.keyboard.press(tab);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("status").filter({ hasText: "zanto starts again" })).toBeVisible();
  expect(await calls(page)).toEqual([["restore_backup", { id: "backup-1", typed: "restore" }]]);
  // Nothing more can be changed now.
  await expect(button(page, "Back up…")).toHaveCount(0);
});

test("a refused backup says why", async ({ page }) => {
  await open(page, "Data");
  await set(page, "inspect_backup", { error: "This file isn't a backup of zanto." });
  await button(page, "Restore…").click();
  await expect(page.getByRole("alert")).toHaveText("This file isn't a backup of zanto.");
  await set(page, "inspect_backup", { answer: null });
  await button(page, "Restore…").click();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(dialog(page)).toHaveCount(0);
});

test("copies: size, show, delete after a question", async ({ page }) => {
  await open(page, "Data");
  const copy = page.getByRole("listitem").filter({ hasText: "Before an update" });
  await expect(copy).toContainText("1 Dec 2026, 09:00 · 2.4 MB");
  await set(page, "show_in_finder", {});
  await copy.getByRole("button", { name: /^Show/ }).click();
  expect(await calls(page)).toEqual([["show_in_finder", { path: "/mock/before-update-2026-12-01-0900.db" }]]);
  await copy.getByRole("button", { name: /^Delete/ }).click();
  await button(page, "Cancel").click();
  await expect(copy).toBeVisible();
  await copy.getByRole("button", { name: /^Delete/ }).click();
  await button(page, "Delete the copy").click();
  await expect(button(page, /^Delete: /)).toHaveCount(0);
  await expect(page.getByText("None yet.")).toBeVisible();
  await expect(page.getByRole("heading", { name: "Copies made by zanto" })).toBeFocused();
});

for (const keep of [true, false]) {
  test(`delete everything, ${keep ? "with" : "without"} a safety copy`, async ({ page }) => {
    await open(page, "Data");
    await set(page, "delete_everything", {});
    if (!keep) await page.getByRole("switch", { name: "Keep a safety copy on this Mac" }).click();
    await button(page, "Delete everything…").click();
    await expect(dialog(page)).toContainText(keep ? "The copies zanto made stay on this Mac, with a new one of today." : "All copies zanto made are deleted too.");
    await page.keyboard.type("delet");
    await expect(button(page, "Delete everything")).toBeDisabled();
    await page.keyboard.type("e");
    await button(page, "Delete everything").click();
    await expect(page.getByRole("status").filter({ hasText: "zanto starts again" })).toBeVisible();
    expect(await calls(page)).toEqual([["delete_everything", { typed: "delete", keepCopy: keep }]]);
  });
}

// ── About ──

test("updates: none, a new one, no network", async ({ page }) => {
  await open(page, "About");
  await expect(page.getByRole("heading", { name: "zanto 1.0.0" })).toBeVisible();
  await button(page, "Check for updates").click();
  await expect(page.getByText("This is the newest version.")).toBeVisible();
  await set(page, "check_update", { error: "zanto couldn't reach GitHub. Check your internet connection and try again." });
  await button(page, "Check for updates").click();
  await expect(page.getByRole("alert")).toContainText("couldn't reach GitHub");
  await expect(page.getByText("This is the newest version.")).toHaveCount(0);
  const url = "https://github.com/someone/zanto/releases/tag/v1.1.0";
  await set(page, "check_update", { answer: { newer: { version: "1.1.0", url } } });
  await set(page, "open_url", {});
  await button(page, "Check for updates").click();
  await expect(page.getByText("Version 1.1.0 is available.")).toBeVisible();
  await button(page, "Open download page").click();
  expect((await calls(page)).pop()).toEqual(["open_url", { url }]);
});

test("zanto asks for updates only on a click", async ({ page }) => {
  await page.goto("/");
  await set(page, "check_update", { answer: { newer: null } });
  const menu = (name: string) => page.getByRole("navigation", { name }).getByRole("button", { name: /^Settings|^About/ });
  await menu("Main menu").click();
  await menu("Settings").click();
  await expect(button(page, "Check for updates")).toBeVisible();
  expect(await calls(page)).toEqual([]);
});

// ── Every section ──

const SECTIONS = ["General", "Money", "Data", "About"];
const COMMAND = { General: "get_settings", Money: "finance_query", Data: "list_copies", About: "about" };

for (const [section, command] of Object.entries(COMMAND)) {
  test(`${section}: waiting, an error, and trying again`, async ({ page }) => {
    await open(page, section === "About" ? "General" : "About");
    await page.evaluate(async (c) => {
      const { commands } = await import(/* @vite-ignore */ "/src/lib/mock/core.ts" as string);
      (window as any).real = commands[c];
    }, command);
    const go = (name: string) => page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name }).click();
    await set(page, command, { never: true });
    await go(section);
    await expect(page.getByRole("status", { name: "Loading" })).toBeVisible();
    await go(section === "About" ? "General" : "About");
    await set(page, command, { error: "The file can't be read." });
    await go(section);
    await expect(page.getByRole("alert")).toContainText("The file can't be read.");
    await page.evaluate(async (c) => {
      const { commands } = await import(/* @vite-ignore */ "/src/lib/mock/core.ts" as string);
      commands[c] = (window as any).real;
    }, command);
    await button(page, "Try again").click();
    await expect(page.getByRole("alert")).toHaveCount(0);
    await expect(page.getByRole("status", { name: "Loading" })).toHaveCount(0);
  });
}

test("nothing here points to an assistant", async ({ page }) => {
  for (const section of SECTIONS) {
    await open(page, section);
    await expect(page.locator("main")).not.toContainText(/\b(AI|ask|chats?|assistant|model|token|provider)\b/i);
  }
});

// ── Trouble and notices ──

const LONG = "/Users/someone/Library/Application Support/a folder with a very long name/zanto/zanto-before-finance-v2-12.db";
const TROUBLE = {
  damaged: "zanto can't read your data. The file is damaged.",
  newer: "Your data was saved by a newer zanto. Please update.",
  locked: "zanto can't open your data. Another program is using it, or zanto isn't allowed to change it.",
  no_space: "The disk is full. Make some room, then try again.",
};

test("damaged data: restore a backup", async ({ page }) => {
  await start(page, { state: "damaged", message: TROUBLE.damaged });
  await page.goto("/");
  await expect(page.getByRole("alert")).toContainText(TROUBLE.damaged);
  await expect(page.getByText("the last one on 1 Dec 2026")).toBeVisible();
  await set(page, "show_in_finder", {});
  await button(page, "Show the file").click();
  expect(await calls(page)).toEqual([["show_in_finder", { path: "/mock/zanto.db" }]]);
  await set(page, "inspect_backup", { error: "This backup was made by a newer zanto." });
  await button(page, "Restore a backup…").click();
  await expect(page.getByText("made by a newer zanto")).toBeVisible();
  await set(page, "inspect_backup", { answer: { id: "7", date: "2026-12-01 09:00", accounts: 1, transactions: 1, chats: 0 } });
  await button(page, "Restore a backup…").click();
  await expect(dialog(page)).toContainText("Restore the backup of 1 Dec 2026, 09:00?");
  await expect(dialog(page)).toContainText("1 account and 1 transaction,");
  await page.keyboard.type("restore");
  await button(page, "Restore").click();
  await expect(page.getByRole("status").filter({ hasText: "zanto starts again" })).toBeVisible();
  await expect(button(page, "Start empty…")).toHaveCount(0);
});

test("trying again without success says so", async ({ page }) => {
  await start(page, { state: "locked", message: TROUBLE.locked });
  await page.goto("/");
  await button(page, "Try again").click();
  await expect(page.getByText("It still doesn't work.")).toBeVisible();
});

test("damaged data: start empty asks first", async ({ page }) => {
  await start(page, { state: "damaged", message: TROUBLE.damaged, backups: [] });
  await page.goto("/");
  await expect(page.getByText("the last one on")).toHaveCount(0);
  await button(page, "Start empty…").click();
  await expect(dialog(page)).toContainText("The damaged file stays on this Mac");
  await button(page, "Cancel").click();
  await expect(page.getByRole("alert")).toContainText(TROUBLE.damaged);
  await button(page, "Start empty…").click();
  await button(page, "Start empty").click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Welcome to zanto");
});

test("data of a newer zanto leads to the update, and can't be thrown away", async ({ page }) => {
  await start(page, { state: "newer", message: TROUBLE.newer });
  await page.goto("/");
  await expect(page.getByRole("alert")).toContainText(TROUBLE.newer);
  await expect(button(page, "Check for updates")).toBeVisible();
  await expect(button(page, /empty|restore/i)).toHaveCount(0);
});

test("a message about the start can be put away and doesn't come back", async ({ page }) => {
  await start(page, { message: "The backup was not restored. Your data is as before." });
  await page.goto("/");
  await expect(page.getByRole("alert")).toContainText("Your data is as before.");
  await button(page, "OK").click();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(page.getByRole("heading", { level: 1 })).toBeFocused();
  await page.keyboard.press("ControlOrMeta+2");
  await ask(page, "setLook", { hideAmounts: true });
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Transactions");
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("old data is named above the first page, with Show and OK", async ({ page }) => {
  await page.addInitScript(() => Object.assign(window, { __mockEmpty: true }));
  await start(page, { oldDataCopy: LONG });
  await page.goto("/");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Welcome to zanto");
  await expect(page.getByRole("alert")).toContainText("zanto-before-finance-v2-12.db");
  await set(page, "show_in_finder", {});
  await button(page, "Show").click();
  expect(await calls(page)).toEqual([["show_in_finder", { path: LONG }]]);
  await button(page, "OK").click();
  await expect(page.getByRole("alert")).toHaveCount(0);
});

// ── Widths ──

for (const scheme of ["light", "dark"] as const) {
  test(`every section and state fits, ${scheme}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    const fits = async (what: string) => {
      const wide = await page.locator("main").evaluate((el) =>
        [el, ...el.querySelectorAll("*")]
          .filter((e) => e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).display !== "inline" && !e.matches("select, input, .sr-only"))
          .map((e) => e.outerHTML.slice(0, 80)),
      );
      expect(wide, what).toEqual([]);
    };
    // The page itself, not the window: 380 px beside the menu.
    for (const width of [900, 380 + 232]) {
      await page.setViewportSize({ width, height: 700 });
      for (const section of SECTIONS) {
        await open(page, section);
        await expect(page.locator("main section").first()).toBeVisible();
        await fits(`${section} at ${width}`);
      }
    }
    await start(page, { path: LONG, settings: "damaged", oldDataCopy: LONG, message: "The backup was not restored." });
    await open(page, "Data");
    await fits("long path");
    for (const [state, message] of Object.entries(TROUBLE)) {
      await start(page, { path: LONG, state, message });
      for (const width of [900, 380]) {
        await page.setViewportSize({ width, height: 700 });
        await page.goto("/");
        await expect(page.getByRole("alert")).toContainText(message);
        await fits(`${state} at ${width}`);
      }
    }
  });
}

test("a server elsewhere is named by its host, also where finance data may go", async ({ page }) => {
  const server = { address: "https://models.example.com", window: null, keySaved: false, online: true, host: "models.example.com" };
  const off = { ...server, address: null, host: null };
  await page.addInitScript((g) => Object.assign(window, g), {
    __mockSettings: {
      assistant: { on: true, provider: "server", model: "mock-local" },
      providers: { ollama: { ...off, online: false }, anthropic: off, openai: off, gemini: off, server },
      financeConsent: ["server"],
    },
  });
  await open(page, "Assistant");
  await expect(page.locator("main")).toContainText("Online: models.example.com · mock-local");
  await button(page, "Stop sending finance data to models.example.com").click();
  await expect(page.locator("main")).toContainText("No online service may see your finance data.");
});
