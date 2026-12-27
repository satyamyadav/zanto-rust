import { expect, type Locator, type Page } from "@playwright/test";

export const title = (page: Page) => page.getByRole("heading", { level: 1 });
export const button = (at: Page | Locator, name: string | RegExp) => at.getByRole("button", { name, exact: typeof name === "string" });
/** The line at the bottom, with Undo. */
export const toast = (page: Page) => page.getByRole("group", { name: "Last change" });
export const row = (page: Page, name: string | RegExp) => page.getByRole("table", { name: "Payments" }).getByRole("row").filter({ hasText: name });

/** The mock's data is from 20 December 2026. */
export async function start(page: Page, set: object = {}) {
  await page.clock.setFixedTime(new Date("2026-12-20T10:00:00"));
  await page.addInitScript((s) => Object.assign(window, s), set);
  await page.goto("/");
  await expect(title(page)).toBeVisible();
  await load(page);
}
/**
 * Parts of the app for `page.evaluate`, as `window.app`. Loaded once, by a script tag: Chrome sometimes drops
 * the promise of an `evaluate` that waits for an `import()`, and Playwright then speaks of a navigation.
 */
export const load = (page: Page) =>
  page.addScriptTag({ type: "module", content: `
    import { nav } from "/src/lib/stores/nav.svelte.ts";
    import { ipc } from "/src/lib/ipc.ts";
    import { commands } from "/src/lib/mock/core.ts";
    import { emitDrop } from "/src/lib/mock/webviewWindow.ts";
    import { parseAmount } from "/src/lib/finance/parts/money.ts";
    window.app = { nav, ipc, commands, emitDrop, parseAmount };` }).then(() => page.waitForFunction(() => "app" in window));

/** Opens a page as a link in the app would. */
export const go = (page: Page, to: object) =>
  page.evaluate((to) => (window as any).app.nav.go(to), to);

/** The mock picks the case from the file name (see mock/ledger.ts). */
export async function choose(page: Page, ...files: string[]) {
  await page.evaluate((f) => ((window as any).__mockFiles = f), files.map((f) => `/files/${f}`));
  await button(page, "Choose files").click();
}
export const drop = (page: Page, ...files: string[]) =>
  page.evaluate((paths) => (window as any).app.emitDrop({ type: "drop", paths }), files.map((f) => `/files/${f}`));
export const file = (page: Page, name: string) => page.getByRole("region", { name, exact: true });

/** "−1,204.50 USD" as a number. */
export const value = (text: string) => Number(text.replace("−", "-").replace(/[^\d.-]/g, ""));
/** All rows in the list, money in minus money out. */
export async function sumOfRows(page: Page) {
  const cells = await page.getByRole("table", { name: "Payments" }).getByRole("row").filter({ has: page.getByRole("checkbox", { name: /^Select (?!all)/ }) })
    .evaluateAll((rows) => rows.map((r) => r.lastElementChild!.textContent!));
  return Math.round(cells.reduce((n, c) => n + value(c), 0) * 100) / 100;
}
