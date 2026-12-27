// Days are "2026-12-31", months "2026-12", as in `ipc.ts`.

const iso = (d: Date) => d.toISOString().slice(0, 10);

/** On this computer's clock. */
export const today = () => new Date().toLocaleDateString("en-CA");

/** A whole date. While a year is typed, the field gives 0002, 0020 and 0202 first. */
export const isDay = (text: string) => text >= "1900";

export function plusDays(day: string, days: number): string {
  const d = new Date(`${day}T00:00:00Z`);
  d.setUTCDate(d.getUTCDate() + days);
  return iso(d);
}

export function daysOf(month: string): { from: string; to: string } {
  const [y, m] = month.split("-").map(Number);
  return { from: `${month}-01`, to: iso(new Date(Date.UTC(y, m, 0))) };
}

/** The month that `from` and `to` are exactly, or null. */
export function monthOf(from?: string, to?: string): string | null {
  const month = from?.slice(0, 7);
  return month && from === daysOf(month).from && to === daysOf(month).to ? month : null;
}
