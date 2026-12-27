// Amounts as text in a form. How they are shown: `$lib/format`.

const DECIMAL = new Intl.NumberFormat().formatToParts(1.5).find((p) => p.type === "decimal")!.value;

const digitsOf = (currency: string) =>
  new Intl.NumberFormat("en", { style: "currency", currency }).resolvedOptions().maximumFractionDigits!;

/** What the user typed: "1,234.50", "12,5", "−20". null: no amount, or it could mean two things. */
export const parseAmount = (text: string, currency: string) => parseNumber(text, digitsOf(currency));

/** The same for a number that isn't an amount, with at most so many `digits` after the point. */
export function parseNumber(text: string, digits: number): number | null {
  const [, minus, body] = text.replace(/[\s'’]/g, "").match(/^([-−]?)(\d[\d.,]*)$/) ?? [];
  if (!body) return null;
  const last = Math.max(body.lastIndexOf("."), body.lastIndexOf(","));
  let [whole, rest] = [body, ""];
  if (last > 0) {
    const sign = body[last];
    const once = body.indexOf(sign) === last;
    const both = body.includes(sign === "." ? "," : ".");
    // "1,234" is a thousand where the comma separates thousands. "0,925" never is.
    if (once && (both || body.length - last !== 4 || sign === DECIMAL || last === 1 && body[0] === "0")) [whole, rest] = [body.slice(0, last), body.slice(last + 1)];
  }
  if (!/^(\d+|\d{1,3}([.,])(\d{2,3}\2)*\d{3})$/.test(whole) || !/^\d*$/.test(rest) || rest.length > digits) return null;
  return Number(`${minus && "-"}${whole.replace(/[.,]/g, "")}.${rest || 0}`);
}

/** For a field that `parseAmount` reads again. */
export function amountText(value: number, currency: string): string {
  const digits = digitsOf(currency);
  return new Intl.NumberFormat(undefined, { useGrouping: false, minimumFractionDigits: digits, maximumFractionDigits: digits }).format(value);
}

export const AMOUNT_HINT = "Type an amount like 12.50.";

const names = new Intl.DisplayNames(["en"], { type: "currency" });
export const CURRENCIES = Intl.supportedValuesOf("currency").map((code) => ({ code, name: names.of(code) ?? code }));

const EURO = ["AT", "BE", "BG", "CY", "DE", "EE", "ES", "FI", "FR", "GR", "HR", "IE", "IT", "LT", "LU", "LV", "MT", "NL", "PT", "SI", "SK"];
const OTHERS: Record<string, string> = {
  US: "USD", GB: "GBP", IN: "INR", AE: "AED", SA: "SAR", QA: "QAR", KW: "KWD", BH: "BHD", OM: "OMR", AU: "AUD", CA: "CAD", NZ: "NZD",
  CH: "CHF", SE: "SEK", NO: "NOK", DK: "DKK", PL: "PLN", CZ: "CZK", JP: "JPY", SG: "SGD", ZA: "ZAR", BR: "BRL", MX: "MXN",
};
/** From the region of this Mac. "": unknown, so the user chooses. */
export function currencyHere(language = navigator.language): string {
  const region = new Intl.Locale(language).maximize().region ?? "";
  return EURO.includes(region) ? "EUR" : (OTHERS[region] ?? "");
}
