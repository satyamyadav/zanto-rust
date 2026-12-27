import { test, expect } from "@playwright/test";
import { daysOf, monthOf, plusDays } from "../../src/lib/finance/parts/days";
import { currencyHere } from "../../src/lib/finance/parts/money";

test("a month is its first and last day", () => {
  expect(daysOf("2026-12")).toEqual({ from: "2026-12-01", to: "2026-12-31" });
  expect(daysOf("2028-02").to).toBe("2028-02-29");
  expect(monthOf("2026-02-01", "2026-02-28")).toBe("2026-02");
  expect(monthOf("2026-02-01", "2026-02-27")).toBeNull();
  expect(monthOf("2026-02-01")).toBeNull();
  expect(plusDays("2026-12-31", 1)).toBe("2027-01-01");
});

test("the currency comes from the region, or is asked", () => {
  expect(currencyHere("de-DE")).toBe("EUR");
  expect(currencyHere("en-IN")).toBe("INR");
  expect(currencyHere("en-AQ")).toBe("");
});

for (const [locale, thousand] of [["en-US", 1234], ["de-DE", null]] as const) {
  test(`typed amounts are never guessed (${locale})`, async ({ browser }) => {
    const page = await (await browser.newContext({ locale })).newPage();
    await page.goto("/");
    const read = (list: [string, string][]) =>
      page.evaluate(async (list) => {
        const { parseAmount } = await import(/* @vite-ignore */ "/src/lib/finance/parts/money.ts" as string);
        return list.map(([text, currency]) => parseAmount(text, currency));
      }, list);
    const good: [string, string, number][] = [
      ["12", "USD", 12], ["12.5", "USD", 12.5], ["12,50", "USD", 12.5], ["1,234.50", "USD", 1234.5], ["1.234,50", "USD", 1234.5],
      ["1 234,5", "USD", 1234.5], ["1'234.50", "USD", 1234.5], ["1,234,567", "USD", 1234567], ["12,34,567.80", "INR", 1234567.8],
      ["-20", "USD", -20], ["−20", "USD", -20], ["1.234", "KWD", locale === "en-US" ? 1.234 : 1234], ["500", "JPY", 500],
    ];
    expect(await read(good.map(([t, c]) => [t, c]))).toEqual(good.map(([, , n]) => n));
    const bad = ["", "abc", "12.345.6", "1.2.3", "12.345,678", "12 USD", "--5", ".", "5-", "1,23,4"];
    expect(await read(bad.map((t) => [t, "USD"]))).toEqual(bad.map(() => null));
    expect(await read([["0.5", "JPY"]])).toEqual([null]);
    expect(await read([["1,234", "USD"]])).toEqual([thousand]);
  });
}
