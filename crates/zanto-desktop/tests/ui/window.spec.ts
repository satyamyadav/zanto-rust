import { test, expect, type Page } from "@playwright/test";
import { load } from "./app";

const title = (page: Page) => page.getByRole("heading", { level: 1 });
const menu = (page: Page) => page.getByRole("navigation", { name: "Main menu" });
const NAMES = ["Overview", "Transactions", "Accounts", "Budgets", "Import", "Settings"];
const setup = (page: Page, set: object) => page.addInitScript((s) => Object.assign(window, s), set);
/** Calls the store as a page would. */
const nav = (page: Page, call: string, ...args: unknown[]) =>
  page.evaluate(([call, args]) => {
    const { nav } = (window as any).app;
    nav[call as string](...(args as unknown[]));
    return { page: nav.page, back: nav.canGoBack, forward: nav.canGoForward };
  }, [call, args]);

test("every page opens from the menu, by mouse and by key", async ({ page }) => {
  await page.goto("/");
  await expect(title(page)).toHaveText("Overview");
  // Overview is open already, so it comes last.
  for (const name of [...NAMES.slice(1), "Overview"]) {
    const item = menu(page).getByRole("button", { name });
    await item.click();
    await expect(title(page)).toHaveText(name);
    await expect(title(page)).toBeFocused();
    await expect(item).toHaveAttribute("aria-current", "page");
    await expect(menu(page).locator("[aria-current]")).toHaveCount(1);
  }
  for (const [i, name] of NAMES.entries()) {
    await page.keyboard.press(name === "Settings" ? "ControlOrMeta+," : `ControlOrMeta+${i + 1}`);
    await expect(title(page)).toHaveText(name);
  }
});

test("back and forward bring filters and scroll position", async ({ page }) => {
  await page.goto("/");
  await load(page);
  await expect(title(page)).toHaveText("Overview");
  await nav(page, "go", { kind: "budgets", month: "2026-10" });
  await nav(page, "replace", { kind: "budgets", month: "2026-11" });
  // A long page, as in the finished app.
  const main = page.locator("main");
  const grow = () => main.evaluate((el) => el.firstElementChild!.append(Object.assign(document.createElement("div"), { id: "long", style: "height: 4000px" })));
  await grow();
  await main.evaluate((el) => (el.scrollTop = 1500));
  await menu(page).getByRole("button", { name: "Accounts" }).click();
  await expect(title(page)).toHaveText("Accounts");
  expect(await main.evaluate((el) => el.scrollTop)).toBe(0);
  // Its content comes a moment later.
  await main.evaluate((el) => el.querySelector("#long")!.remove());
  await page.keyboard.press("ControlOrMeta+[");
  await expect(title(page)).toHaveText("Budgets");
  await grow();
  await expect.poll(() => main.evaluate((el) => el.scrollTop)).toBe(1500);
  expect((await nav(page, "replace", { kind: "budgets" })).forward).toBe(true);
  await page.keyboard.press("ControlOrMeta+]");
  await expect(title(page)).toHaveText("Accounts");
  // Going on from the middle drops what was ahead.
  await page.keyboard.press("ControlOrMeta+[");
  expect((await nav(page, "go", { kind: "import" })).forward).toBe(false);
  // The page that is open already is no step.
  await page.keyboard.press("ControlOrMeta+[");
  await expect(title(page)).toHaveText("Budgets");
  expect((await nav(page, "go", { kind: "budgets" })).forward).toBe(true);
});

test("replace with another page moves the focus and leaves no step", async ({ page }) => {
  await setup(page, { __mockEmpty: true });
  await page.goto("/");
  await load(page);
  await expect(title(page)).toHaveText("Welcome to zanto");
  expect((await nav(page, "replace", { kind: "overview" })).back).toBe(false);
  await expect(title(page)).toHaveText("Overview");
  await expect(title(page)).toBeFocused();
});

test("keys: undo and search, but not while typing or behind a question", async ({ page }) => {
  await page.goto("/");
  await load(page);
  await expect(title(page)).toHaveText("Overview");
  await page.locator("main > div").evaluate((el) => {
    for (const type of ["search", "checkbox"]) el.append(Object.assign(document.createElement("input"), { type }));
  });
  const say = () =>
    page.evaluate(() => (window as any).app.say("Deleted 1 payment", async () => {}));
  const toast = page.getByRole("group", { name: "Last change" });
  await say();
  await page.keyboard.press("ControlOrMeta+f");
  await expect(page.getByRole("searchbox")).toBeFocused();
  await page.keyboard.press("ControlOrMeta+z");
  await expect(toast).toContainText("Deleted 1 payment");
  await page.getByRole("checkbox").focus();
  await page.keyboard.press("ControlOrMeta+z");
  await expect(toast).toContainText("Undone");

  await page.evaluate(() => void (window as any).app.confirm({ title: "Delete it?", action: "Delete" }));
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.keyboard.press("ControlOrMeta+2");
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.getByRole("button", { name: "Cancel" }).click();
  await expect(title(page)).toHaveText("Overview");
});

test("at most 50 steps back", async ({ page }) => {
  await page.goto("/");
  await load(page);
  await expect(title(page)).toHaveText("Overview");
  for (let i = 0; i < 60; i++) await nav(page, "go", { kind: "accounts", accountId: i });
  let state = await nav(page, "back");
  let steps = 1;
  for (; state.back; steps++) state = await nav(page, "back");
  expect(steps).toBe(50);
  expect(state.page).toEqual({ kind: "accounts", accountId: 9 });
});

test("the menu folds, stays folded, and its names stay readable", async ({ page }) => {
  await page.goto("/");
  await expect(menu(page)).toHaveCSS("width", "232px");
  await page.keyboard.press("ControlOrMeta+b");
  await expect(menu(page)).toHaveCSS("width", "56px");
  await page.reload();
  await expect(menu(page)).toHaveCSS("width", "56px");
  const budgets = menu(page).getByRole("button", { name: "Budgets" });
  await expect(budgets).toHaveAttribute("title", /Budgets/);
  await budgets.click();
  await expect(title(page)).toHaveText("Budgets");
});

test("the menu counts what waits, and marks Settings", async ({ page }) => {
  await setup(page, { __mockStart: { settings: "damaged" } });
  await page.goto("/");
  await load(page);
  // One held statement, one balance, two pairs, one statement nobody has compared.
  await expect(menu(page).getByRole("button", { name: "Import, 5 waiting for you" })).toBeVisible();
  await expect(menu(page).getByRole("button", { name: "Settings, needs your attention" })).toBeVisible();
  await page.evaluate(() => (window as any).app.ipc.resetSettings());
  await expect(menu(page).getByRole("button", { name: "Settings", exact: true })).toBeVisible();
});

test("without an account it opens on the first start", async ({ page }) => {
  await setup(page, { __mockEmpty: true });
  await page.goto("/");
  await expect(title(page)).toHaveText("Welcome to zanto");
  await page.getByRole("button", { name: "Skip" }).click();
  await expect(title(page)).toHaveText("Overview");
  await page.getByRole("button", { name: "Import a statement" }).click();
  await expect(title(page)).toHaveText("Import");
});

test("data that can't be opened: the reason, and Try again", async ({ page }) => {
  await setup(page, { __mockStart: { state: "locked", message: "zanto can't open your data." } });
  await page.goto("/");
  await expect(page.getByRole("alert")).toContainText("zanto can't open your data.");
  await expect(menu(page)).toHaveCount(0);
  await page.keyboard.press("ControlOrMeta+2");
  await page.evaluate(() => ((window as any).__mockStart = undefined));
  await page.getByRole("button", { name: "Try again" }).click();
  await expect(title(page)).toHaveText("Overview");
});

test("a message about the start is above the page", async ({ page }) => {
  await setup(page, { __mockStart: { message: "The restore didn't work. Your data is as before." } });
  await page.goto("/");
  await expect(title(page)).toHaveText("Overview");
  await expect(page.getByRole("alert")).toContainText("The restore didn't work.");
});

test("if the accounts can't be read, it isn't a first start", async ({ page }) => {
  await setup(page, { __mockStart: { state: "locked" } });
  await page.goto("/");
  await load(page);
  await expect(page.getByRole("alert")).toBeVisible();
  await page.evaluate(() => {
    const { commands } = (window as any).app;
    commands.finance_query = () => {
      throw "The disk is full.";
    };
    (window as any).__mockStart = undefined;
  });
  await page.getByRole("button", { name: "Try again" }).click();
  await expect(title(page)).toHaveText("Overview");
});

for (const scheme of ["light", "dark"] as const) {
  test(`the ${scheme} colours are readable`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await page.goto("/");
    await expect(title(page)).toHaveText("Overview");
    // [front, back, needed]. "destructive/15 popover": 15 % of the one on the other.
    const hover = scheme === "light" ? 15 : 30;
    const pairs: [string, string, number][] = [
      ["foreground", "background", 4.5],
      ["muted-foreground", "background", 4.5],
      ["muted-foreground", "card", 4.5],
      ["muted-foreground", "muted", 4.5],
      ["muted-foreground", "sidebar", 4.5],
      ["foreground", "chat", 4.5],
      ["muted-foreground", "chat", 4.5],
      ["input", "chat", 3],
      ["sidebar-accent-foreground", "sidebar-accent", 4.5],
      ["primary-foreground", "primary", 4.5],
      ["success-soft-foreground", "success-soft", 4.5],
      ["warning-soft-foreground", "warning-soft", 4.5],
      ["destructive-soft-foreground", "destructive-soft", 4.5],
      ["destructive-soft-foreground", `destructive/${hover} popover`, 4.5],
      ["destructive", "card", 4.5],
      ["ring", "background", 3],
      ["input", "background", 3],
      ["input", "card", 3],
    ];
    const poor = await page.evaluate((pairs) => {
      const css = getComputedStyle(document.documentElement);
      const c = document.createElement("canvas").getContext("2d", { willReadFrequently: true })!;
      const light = (names: string) => {
        for (const part of names.split(" ").reverse()) {
          const [name, share] = part.split("/");
          c.globalAlpha = Number(share ?? 100) / 100;
          c.fillStyle = css.getPropertyValue(`--${name}`);
          c.fillRect(0, 0, 1, 1);
        }
        const [r, g, b] = [...c.getImageData(0, 0, 1, 1).data].map((v) => (v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
        return 0.2126 * r + 0.7152 * g + 0.0722 * b;
      };
      return pairs.flatMap(([front, back, needed]) => {
        const [a, b] = [light(front), light(back)];
        const ratio = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
        return ratio >= needed ? [] : [`${front} on ${back}: ${ratio.toFixed(2)}`];
      });
    }, pairs);
    expect(poor).toEqual([]);
  });
}

test("nothing scrolls sideways, and nothing is cut off", async ({ page }) => {
  await page.goto("/");
  for (const width of [900, 1100, 1440]) {
    await page.setViewportSize({ width, height: 600 });
    for (const name of NAMES) {
      await menu(page).getByRole("button", { name }).click();
      const wide = await page.locator("main").evaluate((el) => el.scrollWidth - el.clientWidth);
      expect(wide, `${name} at ${width}`).toBe(0);
    }
  }
});

test("without the assistant, only one line in the menu names it", async ({ page }) => {
  await page.goto("/");
  // Nothing saved: the Library is hidden too. The mock starts with saved things.
  await load(page);
  await expect(menu(page)).toContainText("Library");
  await page.evaluate(() => ((window as any).app.assistant.saved = 0));
  for (const name of NAMES) {
    await menu(page).getByRole("button", { name }).click();
    await expect(title(page)).toHaveText(name);
    await expect(page.getByRole("main")).not.toContainText(/\b(AI|ask|chat|assistant|auto-categorize)\b/i);
    expect(await menu(page).innerText()).toMatch(/^[^]*Import\s+(\d+\s+)?Turn on the assistant\s+Settings$/);
  }
});
