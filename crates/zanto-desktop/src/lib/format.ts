// How days and amounts are written, everywhere in the window.

const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/** "2026-12-03" or "2026-12-03 14:05": "3 Dec 2026" */
export function day(date: string): string {
  const [y, m, d] = date.slice(0, 10).split("-").map(Number);
  return `${d} ${MONTHS[m - 1].slice(0, 3)} ${y}`;
}

/** "2026-12": "December 2026" */
export function month(value: string): string {
  const [y, m] = value.split("-").map(Number);
  return `${MONTHS[m - 1]} ${y}`;
}

/** In the Mac's number format. Below 0 always has its sign. `code`: when there is more than
 * one currency. `plus`: for money in, next to money out. */
export function amount(value: number, currency: string, show: { code?: boolean; plus?: boolean } = {}): string {
  const { maximumFractionDigits: digits } = new Intl.NumberFormat("en", { style: "currency", currency }).resolvedOptions();
  const text = new Intl.NumberFormat(undefined, { minimumFractionDigits: digits, maximumFractionDigits: digits }).format(Math.abs(value));
  // What is written as 0 has no sign.
  const zero = !/[1-9]/.test(text);
  const sign = zero ? "" : value < 0 ? "−" : show.plus ? "+" : "";
  return `${sign}${text}${show.code ? ` ${currency}` : ""}`;
}
