import { chromium, type FullConfig } from "@playwright/test";

/**
 * Loads the app once before the tests. The dev server prepares each module at its first request:
 * without this, the first tests of every worker wait for that together, longer than an `expect` does
 * on a busy computer.
 */
export default async function ({ projects }: FullConfig) {
  const browser = await chromium.launch();
  const page = await browser.newPage();
  await page.goto(projects[0].use.baseURL!, { timeout: 120_000 });
  await page.getByRole("heading", { level: 1 }).waitFor({ timeout: 120_000 });
  await browser.close();
}
