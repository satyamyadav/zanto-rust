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
};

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
