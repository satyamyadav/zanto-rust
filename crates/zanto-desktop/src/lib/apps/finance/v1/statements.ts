/** Shapes returned by the statement commands and queries (`import.rs`). */
export type Direction = "in" | "out";

export type Break = {
  row: number | null;
  line: number | null;
  row_id?: number;
  expected: number | null;
  printed: number | null;
};

/** What the user can answer when the file doesn't settle it. */
export type Choices = {
  columns?: Record<string, number>;
  day_first?: boolean;
  decimal?: string;
  unsigned_is?: Direction;
  year?: number;
};

export type ReadResult = {
  problem?: { code: string; text: string };
  account: string;
  currency: string;
  columns: string[];
  sample: string[][];
  asks: (keyof Choices)[];
  choices: Choices;
  status: "verified" | "unverified" | "held" | null;
  start: string;
  end: string;
  row_count: number;
  money_in: number;
  money_out: number;
  opening: number | null;
  opening_confirmed: boolean;
  closing: number | null;
  break: Break | null;
  rows: { date: string; description: string; amount: number; direction: Direction | null }[];
  statement_id?: number;
  asks_opening?: boolean;
  already_there?: number;
  to_review?: number;
};

export type MatchSide = {
  id: number;
  date: string;
  description: string;
  amount: number;
  direction: Direction;
  account: string;
  currency: string;
  statement_id: number | null; // null: typed by the user
  file: string | null;
};

export type Match = {
  id: number;
  kind: "same" | "transfer";
  reason: "near" | "conflict" | "transfer";
  first: MatchSide;
  second: MatchSide;
};

/** How far totals can be trusted. */
export type Quality = {
  matches_waiting: number;
  held_statements: number;
  unverified_statements: number;
  gaps: { account: string; from: string; to: string }[];
};

/** Why the totals may still change, as short sentences. */
export function qualityNotes(q: Quality | undefined): string[] {
  if (!q) return [];
  const some = (n: number, one: string, many: string) => (n ? [n === 1 ? one : many.replace("#", `${n}`)] : []);
  return [
    ...some(q.matches_waiting, "1 pair needs review; both entries count until then.", "# pairs need review; both entries of each count until then."),
    ...some(q.held_statements, "1 statement is held back.", "# statements are held back."),
    ...some(q.unverified_statements, "1 statement isn't confirmed by a balance.", "# statements aren't confirmed by a balance."),
    ...q.gaps.map((g) => `${g.account}: a statement may be missing between ${g.from} and ${g.to}.`),
  ];
}

export type StatementRow = {
  id: number;
  page: number;
  line: number;
  added: boolean;
  ignored: boolean;
  changed: boolean;
  date: string;
  description: string;
  amount: number;
  direction: Direction | null;
  balance: number | null;
  printed: { date: string; description: string; amount: number; direction: Direction | null };
};

export type Statement = {
  id: number;
  file: string;
  account: string;
  currency: string;
  status: string;
  check: string;
  start: string;
  end: string;
  opening: number | null;
  closing: number | null;
  break: Break | null;
  rows: StatementRow[];
  asks_opening?: boolean;
};

export type StatementInfo = { id: number; file: string; account: string; status: string; start: string; end: string };

export const STATUS: Record<string, string> = {
  verified: "Balance checked",
  unverified: "No balance to check",
  held: "Needs your review",
  accepted: "Accepted without a matching balance",
};

export const inputClass =
  "h-8 w-full rounded-md border border-border bg-background px-2 text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring";
