// New pictures of the app with invented data (the mock), light and dark.
// Start `pnpm dev:mock --port 1458` in crates/zanto-desktop, then run `node site/shots.mjs`.
import { createRequire } from "node:module";

const { chromium } = createRequire(new URL("../crates/zanto-desktop/package.json", import.meta.url))("@playwright/test");
const out = (name) => new URL(`public/${name}.png`, import.meta.url).pathname;
const browser = await chromium.launch();

for (const scheme of ["light", "dark"]) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, colorScheme: scheme });
  await page.clock.setFixedTime(new Date("2026-12-20T10:00:00"));
  await page.addInitScript(() => Object.assign(window, { __mockDelay: 0, __mockSettings: { assistant: { on: true, provider: "ollama", model: "mock-small" } } }));
  await page.goto("http://localhost:1458/");
  const shot = async (name) => {
    await page.waitForTimeout(800);
    await page.screenshot({ path: out(name) });
  };
  await page.getByRole("heading", { level: 1 }).waitFor();
  await shot(`shots/overview-${scheme}`);
  if (scheme === "dark") {
    await page.setViewportSize({ width: 1200, height: 630 });
    await shot("og");
    await page.setViewportSize({ width: 1280, height: 800 });
  }
  const box = page.getByRole("textbox", { name: "Message" });
  await box.fill("What did I spend on groceries?");
  await box.press("Enter");
  await page.getByRole("region", { name: "Groceries" }).getByRole("button", { name: "Open" }).click();
  await shot(`shots/chat-${scheme}`);
  await page.evaluate(async () => (await import("/src/lib/stores/nav.svelte.ts")).nav.go({ kind: "categories", section: "shops" }));
  await page.evaluate(async () => {
    const { commands } = await import("/src/lib/mock/core.ts");
    const { shops } = await commands.finance_query({ name: "rules", args: {} });
    const names = ["Groceries", "Eating out", "Transport", "Shopping"];
    commands.suggest_categories = () => shops.map((s, i) => ({ shop: s.shop, category: names[i % names.length] }));
  });
  await page.getByRole("button", { name: "Suggest categories" }).click();
  await shot(`shots/sort-${scheme}`);
  await page.close();
}
await browser.close();
