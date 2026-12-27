import { test, expect } from "@playwright/test";

test("dev:mock server serves the app shell", async ({ page }) => {
  await page.goto("/");
  // The root shows the finance pages.
  await expect(page.locator("main")).toBeVisible();
});
