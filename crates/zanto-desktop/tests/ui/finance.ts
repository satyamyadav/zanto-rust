import { expect, type Locator, type Page } from "@playwright/test";
import { load } from "./app";

export const title = (page: Page) => page.getByRole("heading", { level: 1 });
/** The chat column. */
export const chatColumn = (page: Page) => page.getByRole("region", { name: "Chat", exact: true });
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

/** Below what scrolls: how far a job is, and what finishes it. */
export const bar = (page: Page) => page.getByRole("group", { name: "Next step" });
/** One of the groups in "Needs you". */
export const group = (page: Page, name: string) => page.getByRole("navigation", { name: "What needs you" }).getByRole("button", { name: new RegExp(`^${name}`) });
/** One of the three tabs of Import. */
export const tab = (page: Page, name: "Add files" | "Needs you" | "Imported") =>
  page.getByRole("navigation", { name: "Import" }).getByRole("button", { name: new RegExp(`^${name}`) });

/** "−1,204.50 USD" as a number. */
export const value = (text: string) => Number(text.replace("−", "-").replace(/[^\d.-]/g, ""));
/** All rows in the list, money in minus money out. */
export async function sumOfRows(page: Page) {
  const cells = await page.getByRole("table", { name: "Payments" }).getByRole("row").filter({ has: page.getByRole("checkbox", { name: /^Select (?!all)/ }) })
    .evaluateAll((rows) => rows.map((r) => r.lastElementChild!.textContent!));
  return Math.round(cells.reduce((n, c) => n + value(c), 0) * 100) / 100;
}

/** Puts `change(answer, asked)` between the page and an answer of the mock. A text it throws is the error. */
export const answer = (page: Page, command: string, change: (answer: any, asked: any) => unknown) =>
  page.evaluate(([command, change]) => {
    const { commands } = (window as any).app;
    const w = window as any;
    const real = ((w.__answers ??= {})[command] ??= commands[command]);
    const f = (0, eval)(change);
    commands[command] = async (a: any) => f(await real(a), a);
  }, [command, change.toString()]);
