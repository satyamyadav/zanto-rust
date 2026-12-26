import { test, expect, type Page } from "@playwright/test";

// The fake backend picks the case from the file name (see mock/finance.ts).
async function choose(page: Page, ...files: string[]) {
  await page.evaluate((f) => ((window as any).__mockFiles = f), files.map((f) => `/home/user/${f}`));
  await page.getByRole("button", { name: "Choose files" }).click();
}

test.beforeEach(async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Finance" }).click();
  await page.getByRole("tab", { name: "Import" }).click();
});

const count = async (page: Page, text: string) => {
  await page.getByRole("tab", { name: "Transactions" }).click();
  await expect(page.getByText("NETFLIX.COM").first()).toBeVisible();
  const n = await page.getByText(text).count();
  await page.getByRole("tab", { name: "Import" }).click();
  return n;
};

test("several files at once: each gets its own result", async ({ page }) => {
  await choose(page, "june.pdf", "scan.pdf");
  await expect(page.getByLabel("june.pdf")).toContainText("Balance checked");
  await expect(page.getByLabel("scan.pdf")).toContainText("scans are not supported yet");
  await page.getByRole("button", { name: "Import", exact: true }).click();
  await expect(page.getByLabel("june.pdf")).toContainText("Added to Checking");
  expect(await count(page, "UBER TRIP HELP.UBER.COM")).toBe(1);

  await choose(page, "june.pdf");
  await expect(page.getByLabel("june.pdf")).toContainText("already imported");
  await expect(page.getByRole("button", { name: "Import", exact: true })).toHaveCount(0);
});

test("a password is asked for, and a wrong one can be corrected", async ({ page }) => {
  await choose(page, "locked.pdf");
  const file = page.getByLabel("locked.pdf");
  await file.getByLabel(/^Password/).fill("nope");
  await file.getByRole("button", { name: "Open" }).click();
  await expect(file.getByRole("alert")).toContainText("not correct");
  await file.getByLabel(/^Password/).fill("secret");
  await file.getByRole("button", { name: "Open" }).click();
  await expect(file).toContainText("Balance checked");
});

test("an unclear date order is asked, not guessed", async ({ page }) => {
  await choose(page, "unclear.csv");
  const file = page.getByLabel("unclear.csv");
  await expect(file.getByRole("button", { name: "Continue" })).toBeDisabled();
  await file.getByLabel(/which comes first/).selectOption("day");
  await file.getByRole("button", { name: "Continue" }).click();
  await expect(file).toContainText("Balance checked");
});

test("a held statement stays out of the totals until it is corrected", async ({ page }) => {
  await choose(page, "broken.csv");
  await page.getByRole("button", { name: "Import", exact: true }).click();
  await expect(page.getByLabel("broken.csv")).toContainText("Kept out of your totals");
  expect(await count(page, "UBER TRIP HELP.UBER.COM")).toBe(0);

  // Still there after leaving the tab.
  await page.getByRole("button", { name: "Review" }).click();
  await expect(page.getByRole("status")).toContainText("stops adding up at the marked row");
  const marked = page.locator("tr[aria-current]");
  await expect(marked).toContainText("UBER TRIP");
  // The panel is narrow: amounts and buttons must not be cut off.
  expect(await page.locator("table").evaluate((t) => t.scrollWidth <= t.parentElement!.clientWidth)).toBe(true);
  await marked.getByRole("button", { name: "Edit row" }).click();
  await page.getByRole("dialog").getByLabel("Amount").fill("19.5");
  await page.getByRole("dialog").getByRole("button", { name: "Save" }).click();

  await expect(page.getByRole("status")).toContainText("now adds up");
  await expect(page.getByText(/In the file: .*9\.50/)).toBeVisible();
  await page.getByRole("button", { name: "Add to my transactions" }).click();
  await expect(page.getByText(/Checking .* Balance checked/)).toBeVisible();
  expect(await count(page, "UBER TRIP HELP.UBER.COM")).toBe(1);
});

test("a balance that doesn't add up is only accepted after a second question", async ({ page }) => {
  await choose(page, "broken.csv");
  await page.getByRole("button", { name: "Import", exact: true }).click();
  await page.getByLabel("broken.csv").getByRole("button", { name: "Review" }).click();
  await expect(page.getByRole("button", { name: "Add to my transactions" })).toHaveCount(0);
  await page.getByRole("button", { name: "Accept anyway" }).click();
  await page.getByRole("button", { name: "Add anyway" }).click();
  await expect(page.getByText(/Accepted without a matching balance/)).toBeVisible();
});

test("a possible duplicate counts twice until the user decides", async ({ page }) => {
  await choose(page, "overlap.csv");
  await page.getByRole("button", { name: "Import", exact: true }).click();
  await expect(page.getByLabel("overlap.csv")).toContainText("1 pair needs your review");
  await page.getByRole("tab", { name: "Dashboard" }).click();
  await expect(page.getByText("1 pair needs review; both entries count until then.")).toBeVisible();
  await page.getByRole("button", { name: "Open imports" }).click();

  const pair = page.getByRole("group", { name: "The same transaction twice?" });
  await expect(pair).toContainText("overlap.csv");
  await pair.getByRole("button", { name: "Same, count once" }).click();
  await expect(page.getByLabel("Needs review")).toHaveCount(0);
  expect(await count(page, "WHOLE FOODS #123")).toBe(0);
});
