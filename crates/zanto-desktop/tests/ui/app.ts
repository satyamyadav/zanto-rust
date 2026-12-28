import { expect, type Locator, type Page } from "@playwright/test";

/**
 * Parts of the app for `page.evaluate`, as `window.app`. Loaded once, by a script tag: Chrome sometimes drops
 * the promise of an `evaluate` that waits for an `import()`, and Playwright then speaks of a navigation.
 */
export const load = (page: Page) =>
  run(page, `
    import { nav } from "/src/lib/stores/nav.svelte.ts";
    import { assistant } from "/src/lib/stores/assistant.svelte.ts";
    import { say } from "/src/lib/stores/toast.svelte.ts";
    import { confirm } from "/src/lib/stores/confirm.svelte.ts";
    import { amount } from "/src/lib/format.ts";
    import { ipc } from "/src/lib/ipc.ts";
    import { commands } from "/src/lib/mock/core.ts";
    import { emitDrop } from "/src/lib/mock/webviewWindow.ts";
    import { parseAmount } from "/src/lib/finance/parts/money.ts";
    window.app = { nav, assistant, say, confirm, amount, ipc, commands, emitDrop, parseAmount };`);

/** Runs a module in the page. Its last act is to set `window.app`. */
export async function run(page: Page, module: string) {
  await page.addScriptTag({ type: "module", content: module });
  await page.waitForFunction(() => "app" in window);
}

/** The dialog is gone, and what is under it takes clicks again: bits-ui needs a moment for that. */
export async function closed(dialog: Locator) {
  await expect(dialog).toHaveCount(0);
  await dialog.page().waitForFunction(() => getComputedStyle([...document.querySelectorAll("[role=dialog]")].at(-1) ?? document.body).pointerEvents !== "none");
}
