import { test, expect } from "@playwright/test";
import { amount, day, month } from "../../src/lib/format";
import { load } from "./app";

test("days and months are words", () => {
  expect(day("2026-12-03")).toBe("3 Dec 2026");
  expect(day("2026-05-31 23:59")).toBe("31 May 2026");
  expect(month("2026-01")).toBe("January 2026");
});

test("amounts keep their sign and the decimals of their currency", async ({ browser }) => {
  // The language of the test computer must not matter.
  const page = await (await browser.newContext({ locale: "en-US" })).newPage();
  await page.goto("/");
  await load(page);
  const written = await page.evaluate(() => {
    const { amount } = (window as any).app;
    return [
      amount(1234.5, "USD"),
      amount(-0.1, "USD", { code: true }),
      amount(-0.001, "USD"),
      amount(5, "USD", { plus: true }),
      amount(0, "USD", { plus: true }),
      amount(1500, "JPY"),
      amount(1.5, "KWD"),
    ];
  });
  expect(written).toEqual(["1,234.50", "−0.10 USD", "0.00", "+5.00", "0.00", "1,500", "1.500"]);
  expect(() => amount(1, "USD")).not.toThrow();
});
