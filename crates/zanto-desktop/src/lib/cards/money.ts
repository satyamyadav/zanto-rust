// Money of a block that zanto drew with `report`: written as on the pages of Finance.
import { amount } from "$lib/format";
import { assistant } from "$lib/stores/assistant.svelte";

/** "1,450.00", with `code` "1,450.00 EUR". "•••" while amounts are hidden. A text such as
 * "unknown" stays as it is. */
export function money(value: unknown, currency: string, show: { code?: boolean } = {}): string {
  if (typeof value !== "number") return value === null || value === undefined ? "" : String(value);
  if (!assistant.hideAmounts) return amount(value, currency, show);
  return show.code ? `••• ${currency}` : "•••";
}

/** How many of the currency's smallest unit make one: 100 for EUR, 1 for JPY. */
export function units(currency: string): number {
  const { maximumFractionDigits } = new Intl.NumberFormat("en", { style: "currency", currency }).resolvedOptions();
  return 10 ** (maximumFractionDigits ?? 2);
}
