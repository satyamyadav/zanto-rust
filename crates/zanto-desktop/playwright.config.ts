import { defineConfig, devices } from "@playwright/test";

// One port per copy of the repo (scripts/check.sh sets it), and never a server that is
// already running: it could belong to another copy.
const url = `http://localhost:${process.env.ZANTO_TEST_PORT || 1430}`;

export default defineConfig({
  testDir: "./tests/ui",
  globalSetup: "./tests/ui/warm.ts",
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 2 : 0,
  reporter: process.env.CI ? "list" : "html",
  use: { baseURL: url, trace: "on-first-retry" },
  projects: [
    { name: "chromium", use: { ...devices["Desktop Chrome"] } },
    // The Mac app runs in WebKit.
    { name: "webkit", use: { ...devices["Desktop Safari"] } },
  ],
  webServer: {
    command: "pnpm dev:mock",
    url,
    reuseExistingServer: false,
    timeout: 120_000,
  },
});
