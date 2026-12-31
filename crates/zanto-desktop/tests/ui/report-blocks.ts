// Blocks of the tool `report`, as `assistant/report.rs` sends them. Invented data.

const doubts = [
  "2 possible doubles or transfers wait for an answer",
  "1 statement is held and not counted",
  "a statement of Everyday seems to be missing between 1 Sep 2026 and 30 Sep 2026",
];
const query = (show: string, by: string) => ({ show, by, from: "2026-11-01", to: "2026-11-30", months: null, only: null, as: null });
const block = (kind: string, title: string, data: object) => ({
  kind, title, data: { also: [], doubts: [], notes: [], filter: null, currency: "EUR", exactRows: "filter" in data, ...data }, origin: "app", asOf: "2026-12-20", hasFinance: true,
});
export const filter = { from: "2026-11-01", to: "2026-11-30", counts: "spending", currency: "EUR" };
export const LONG = "The Very Long Testville Harbour Grocery ";

export const byCategory = block("chart", "Spending by category, November 2026 (EUR)", {
  type: "bar", flat: true,
  labels: ["Rent", "Groceries", "Eating out", "Transport", "Utilities", "All others (2)", "Shopping"],
  series: [{ name: "Spent (EUR)", values: [1450, 412.3, 188.5, 96, 84.2, 41.75, -25] }],
  all: {
    labels: ["Rent", "Groceries", "Eating out", "Transport", "Utilities", "Fun", "Health", "Shopping"],
    series: [{ name: "Spent (EUR)", values: [1450, 412.3, 188.5, 96, 84.2, 30, 11.75, -25] }],
  },
  report: query("spending", "category"), filter, total: 2247.75,
  also: [{ currency: "AED", amount: 1200 }],
  notes: ["Shown: November 2026. I didn't get the time you asked for."],
  doubts,
});

export const byMonth = block("chart", "Spending by month, December 2025 to November 2026, the newest 12 months", {
  type: "bar", flat: false,
  labels: ["Dec 2025", "Jan 2026", "Feb 2026", "Mar 2026", "Apr 2026", "May 2026", "Jun 2026", "Jul 2026", "Aug 2026", "Sep 2026", "Oct 2026", "Nov 2026"],
  months: ["2025-12", "2026-01", "2026-02", "2026-03", "2026-04", "2026-05", "2026-06", "2026-07", "2026-08", "2026-09", "2026-10", "2026-11"],
  series: [{ name: "Spent (EUR)", values: [null, 2105.4, 1980, 2240.15, 2011, 1875.55, 2390, 2650.2, 2102, 1999.99, 2180, 2247.75] }],
  report: query("spending", "month"), filter: { ...filter, from: "2025-12-01" },
  notes: ["No data for December 2025."],
});

export const table = block("table", "Spending by shop, November 2026", {
  columns: [{ key: "name", label: "Shop", align: "left" }, { key: "v0", label: "Spent (EUR)", align: "right", money: true }],
  rows: [{ name: LONG, v0: 1204.5 }, { name: "Corner Bakery", v0: -4.5 }],
  full: { [LONG]: `${LONG}Cooperative of Testville` },
  report: query("spending", "shop"), filter,
});

export const budgets = block("table", "Budgets, November 2026", {
  columns: [
    { key: "name", label: "Category", align: "left" },
    ...["Budget", "Spent", "Left", "Over"].map((n) => ({ key: n.toLowerCase(), label: `${n} (EUR)`, align: "right", money: true })),
  ],
  rows: [
    { name: "Eating out", budget: 150, spent: 188.5, left: null, over: 38.5 },
    { name: "Groceries", budget: 450, spent: 412.3, left: 37.7, over: null },
  ],
  report: query("budgets", "category"), filter: { ...filter, categories: ["Eating out", "Groceries"] },
});

const NOT_EXACT = "Not exact: the balance of Old card is unknown.";
export const balances = block("table", "Balances by account, today 20 Dec 2026", {
  columns: [{ key: "name", label: "Account", align: "left" }, { key: "v0", label: "Balance (EUR)", align: "right", money: true }],
  rows: [
    { name: "Fixed deposit", v0: 5000, currency: "EUR" },
    { name: "Everyday", v0: 2310.55, currency: "EUR" },
    { name: "Visa", v0: -340.2, currency: "EUR" },
    { name: "Old card", v0: "unknown", currency: "EUR" },
    { name: "Total", v0: 6970.35, currency: "EUR", note: NOT_EXACT },
  ],
  report: query("balances", "account"),
  notes: ["Includes Fixed deposit, last typed on 3 Mar 2026.", NOT_EXACT],
});

export const balanceMonths = block("chart", "Balances by month, June to November 2026", {
  type: "line", flat: false,
  labels: ["Jun 2026", "Jul 2026", "Aug 2026", "Sep 2026", "Oct 2026", "Nov 2026"],
  months: ["2026-06", "2026-07", "2026-08", "2026-09", "2026-10", "2026-11"],
  series: [{ name: "Balance (EUR)", values: [-400, 250.5, null, 900, 1400, 2310.55] }],
  report: query("balances", "month"),
  notes: [NOT_EXACT],
});

export const number = block("metric", "Balances, today 20 Dec 2026", {
  items: [{ label: "Balance (EUR)", value: 6970.35 }], total: 6970.35,
  report: query("balances", "account"),
  notes: [NOT_EXACT, "Shown: all accounts."],
});
