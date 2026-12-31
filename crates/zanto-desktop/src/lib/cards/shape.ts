// What a card shows, also from saved chats of older versions.
import type { BlockData, BlockKind } from "$lib/ipc";

export type Shown = { kind: BlockKind | "json"; data: any };

/** Old kinds get their new names. */
export function shown(kind: string, data: unknown): Shown {
  const now = ({ kv: "facts", markdown: "text", page: "text" } as Record<string, string>)[kind] ?? kind;
  return { kind: now as Shown["kind"], data };
}

const list = Array.isArray;
/** Whether the data can be drawn. */
export function fits({ kind, data }: Shown): boolean {
  switch (kind) {
    case "text":
    case "html":
      return typeof data === "string";
    case "table":
      return list(data?.columns) && list(data.rows) && data.rows.every((r: unknown) => r !== null && typeof r === "object");
    case "chart":
      return list(data?.labels) && list(data.series) && data.series.every((s: any) => list(s?.values));
    case "metric":
    case "facts":
      return list(data?.items) && data.items.every((i: unknown) => i !== null && typeof i === "object");
    case "list":
      return list(data?.items);
    case "month_summary":
      return list(data?.categories);
    case "transactions":
      return list(data?.rows);
    case "change":
      return typeof data?.text === "string";
    case "json":
      return true;
    default:
      return false;
  }
}

export function empty({ kind, data }: Shown): boolean {
  if (kind === "table") return data.rows.length === 0;
  if (kind === "transactions") return data.rows.length === 0;
  if (kind === "chart") return data.labels.length === 0;
  if (kind === "list" || kind === "metric" || kind === "facts") return data.items.length === 0;
  return false;
}

/** A cell for a spreadsheet, which would run one that starts like a formula. */
function cell(value: unknown): string {
  const text = String(value ?? "").replace(/[\t\r\n]+/g, " ");
  return typeof value === "string" && /^[=+\-@]/.test(text) ? `'${text}` : text;
}
const tsv = (rows: unknown[][]) => rows.map((r) => r.map(cell).join("\t")).join("\n");

export function chartTable(data: BlockData["chart"]): BlockData["table"] {
  // What zanto drew: its table has every row, and says what it doesn't know.
  const drawn = data.report;
  const { labels, series } = (drawn && data.all) || data;
  const none = drawn?.show === "balances" ? "unknown" : drawn ? "no data" : null;
  const by = drawn ? drawn.by[0].toUpperCase() + drawn.by.slice(1) : "";
  return {
    columns: [{ key: "label", label: by }, ...series.map((s, i) => ({ key: `s${i}`, label: s.name, align: "right" as const, ...(drawn && { money: true }) }))],
    rows: labels.map((label, at) => Object.fromEntries([["label", label], ...series.map((s, i) => [`s${i}`, s.values[at] ?? none])])),
  };
}

/** The two cards that only zanto makes, as tables. */
export function appTable({ kind, data }: Shown): BlockData["table"] {
  if (kind === "month_summary") {
    const d = data as BlockData["month_summary"];
    const row = (name: string, amount: number, before: number | undefined) => ({ name, amount, before: before ?? null });
    return {
      columns: [{ key: "name", label: "" }, { key: "amount", label: `Amount (${d.currency})`, align: "right" }, { key: "before", label: "Month before", align: "right" }],
      rows: [
        row("Income", d.income, d.previous?.income),
        row("Spent", d.spent, d.previous?.spent),
        row("Left over", d.net, d.previous?.net),
        ...d.categories.map((c) => row(c.name, c.amount, c.previous)),
      ],
    };
  }
  const d = data as BlockData["transactions"];
  return {
    columns: [{ key: "date", label: "Date" }, { key: "name", label: "Name" }, { key: "amount", label: "Amount", align: "right" }, { key: "currency", label: "Currency" }, { key: "category", label: "Category" }],
    rows: d.rows.map((t) => ({ date: t.date, name: t.name, amount: t.direction === "out" ? -t.amount : t.amount, currency: t.currency, category: t.category })),
  };
}

export function copyText(card: Shown): string {
  const { kind, data } = card;
  if (kind === "text" || kind === "html") return data;
  if (kind === "list") return data.items.join("\n");
  if (kind === "metric" || kind === "facts") return tsv(data.items.map((i: any) => [i.label, i.value, i.note]));
  if (kind === "change") return data.text;
  if (kind === "json") return JSON.stringify(data, null, 2);
  const table: BlockData["table"] = kind === "table" ? data : kind === "chart" ? chartTable(data) : appTable(card);
  return tsv([table.columns.map((c) => c.label), ...table.rows.map((r) => table.columns.map((c) => r[c.key]))]);
}
