import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";

// ── Data ─────────────────────────────────────────────────────────────────────
// Amounts are ordinary numbers in the currency's main unit. Days are "2026-12-31",
// months "2026-12".

export type Direction = "in" | "out";
export type Money = { currency: string; amount: number };
export type Sum = { currency: string; in: number; out: number };

/** Every part narrows the result. `from`, `to`, `min` and `max` are included. */
export type TxFilter = {
  /** In the name, the shop or the note, or exactly the amount. */
  text?: string;
  from?: string;
  to?: string;
  accountIds?: number[];
  /** null: without a category. */
  categories?: (string | null)[];
  /** "in" and "out" leave out transfers. */
  kind?: Direction | "transfer";
  min?: number;
  max?: number;
  statementId?: number;
  excluded?: boolean;
  currency?: string;
  /** Exactly the rows behind that total, refunds included. For spending: total = out − in. */
  counts?: "income" | "spending" | "both";
};

export type Tx = {
  id: number;
  date: string;
  name: string;
  /** The name in its normal form, as in `Shop`: the text for a rule. */
  shop: string;
  note: string;
  /** Always above 0; `direction` says which way. */
  amount: number;
  currency: string;
  direction: Direction;
  /** "payment": a card bill, on the card's side. */
  kind: "income" | "expense" | "refund" | "payment" | "transfer";
  accountId: number;
  account: string;
  category: string | null;
  categoryBy: "user" | "rule" | "ai" | "file" | null;
  /** Not counted. "transfer": zanto has no payment for the other side. */
  excluded: "transfer" | "other" | null;
  edited: boolean;
  source: "manual" | "import";
  statement?: { id: number; file: string; page: number; line: number; text: string };
  /** `otherId`: the payment on the other side. */
  transfer?: { otherId: number; otherAccount: string; otherAmount: number; otherCurrency: string };
};

/** Why totals may still change. */
export type Quality = {
  matchesWaiting: number;
  heldStatements: number;
  uncheckedStatements: number;
  /** `key` is for `dismiss`. */
  gaps: { key: string; accountId: number; account: string; from: string; to: string }[];
};

export type AccountType = "checking" | "savings" | "credit" | "cash" | "investment";
export type Account = {
  id: number;
  name: string;
  type: AccountType;
  currency: string;
  /** Below 0: owed, also on a card. */
  balance: number;
  /** The day the known balance belongs to. null: unknown, `balance` is only the sum of the rows,
   * or 0 for a deposit or investment. There it is the day of the last typed balance, and
   * `balance` is that one plus the transfers after its day. */
  balanceDate: string | null;
  /** The last day with data. Deposit or investment: the later of the typed day and the last
   * transfer counted, null without a typed balance. */
  asOf: string | null;
  /** Deposit or investment only: the transfers after the typed day, or all without one. */
  transfers?: number;
  closed: boolean;
  /** Can't be deleted, only closed, and keeps its currency. */
  inUse: boolean;
  lastStatement: { id: number; file: string; end: string } | null;
  /** The last statement ended more than 35 days ago. */
  importDue: boolean;
  /** Deposit or investment only: the typed balance is older than 35 days and still counts. */
  balanceOld?: boolean;
  /** A checked statement says something else than the balance the user typed. */
  question: { key: string; date: string; typed: number | null; statement: number; statementId: number; file: string } | null;
};
export type Rate = { from: string; rate: number; date: string };
export type AccountTotals = {
  accounts: Account[];
  totals: Money[];
  /** null: only one currency, or a rate is missing. */
  combined: Money | null;
  rates: Rate[];
};

export type Budget = { id: number; category: string; currency: string; limit: number; spent: number; left: number };
export type Goal = {
  id: number;
  name: string;
  kind: "savings" | "debt";
  accountId: number | null;
  account: string | null;
  currency: string;
  /** Savings: what to reach. Debt: what was owed at the start. */
  target: number;
  /** null, like `rest` and `monthly`: the balance of the account is unknown. */
  reached: number | null;
  rest: number | null;
  targetDate: string | null;
  /** Needed per month until `targetDate`. */
  monthly: number | null;
  problem: "no_account" | "not_counted" | null;
};
export type Category = {
  id: number;
  name: string;
  type: "income" | "expense";
  count: number;
  budgets: number;
  rules: number;
};
/** `contains` is compared with the name and with the shop, ignoring case. */
export type Rule = { id: number; contains: string; category: string; count: number };
/** Payments of one shop without a category. `shop`: the name in lower case, without digits, dates,
 * `*` and `#` ("NETFLIX 0312" = "netflix"). If nothing is left, the whole name in lower case. */
export type Shop = { shop: string; name: string; count: number; sums: Sum[] };
export type Subscription = {
  id: string;
  shop: string;
  name: string;
  category: string | null;
  currency: string;
  amount: number;
  /** With `shop` as `text`, the filter for its rows. */
  min: number;
  max: number;
  lastDate: string;
  nextDate: string;
  byHand: boolean;
};

export type LeftToSpend =
  | { state: "ok"; amount: number; income: number; spent: number; budgets: number; subscriptions: number }
  | { state: "no_income" | "old_data" };
export type Overview = AccountTotals & {
  month: string;
  thisMonth: string;
  /** With data, and this month. Newest first. */
  months: string[];
  latestMonth: string | null;
  currency: string;
  currencies: string[];
  /** Payments in this month and currency. */
  count: number;
  spent: number;
  income: number;
  net: number;
  /** null: another month or currency, where it has no meaning. */
  leftToSpend: LeftToSpend | null;
  /** For the chart: six months, oldest first. The block `month` is in, the same for all six. See
   * overview.rs. */
  byMonth: { month: string; income: number; spent: number }[];
  /** The month before the open one. null: it is before the first payment. */
  before: { month: string; income: number; spent: number } | null;
  /** The 5 largest. With `others` they add up to `spent`. */
  categories: { category: string | null; amount: number }[];
  others: { categories: (string | null)[]; amount: number } | null;
  /** The 4 fullest. */
  budgets: Budget[];
  /** The next one first. */
  subscriptions: Subscription[];
  subscriptionsTotal: number;
  /** In all months and currencies: `{categories: [null], counts: "both"}`. */
  uncategorized: number;
  quality: Quality;
};

// ── Statements ───────────────────────────────────────────────────────────────

export type StatementStatus = "verified" | "unverified" | "held" | "accepted";
export type StatementInfo = {
  id: number;
  file: string;
  accountId: number;
  account: string;
  currency: string;
  start: string;
  end: string;
  status: StatementStatus;
  /** "I checked these rows." */
  checked: boolean;
  rowCount: number;
  /** Typed in by text recognition: every payment is confirmed before it counts. */
  scan?: true;
};
export type PrintedRow = { date: string; description: string; amount: number; direction: Direction | null };
export type StatementRow = PrintedRow & {
  id: number;
  page: number;
  line: number;
  added: boolean;
  ignored: boolean;
  changed: boolean;
  balance: number | null;
  printed: PrintedRow;
  /** Scans only: why it needs a second look ("" if nothing does), the user's yes, and how far
   * down its page it is, 0 to 1. */
  doubt?: string;
  confirmed?: boolean;
  place?: number | null;
};
/** Where the balance stops adding up. No row: the closing balance doesn't fit.
 * `expected` is null if the row doesn't say whether money came in or went out. */
export type Break = { row: number | null; rowId: number | null; line: number | null; expected: number | null; printed: number | null };
export type Statement = StatementInfo & {
  check: "verified" | "unverified" | "held";
  opening: number | null;
  closing: number | null;
  break: Break | null;
  /** What the reading of the file said, as in `ReadFile`. */
  notes: string[];
  rows: StatementRow[];
  /** Scans only: the user's yes to each balance. */
  openingOk?: boolean;
  closingOk?: boolean;
  /** What `remove_statement` would do. null: held, nothing is counted yet. */
  removal: { removed: number; edited: number; stay: number } | null;
};

export type ColumnUse = "date" | "description" | "reference" | "category" | "debit" | "credit" | "amount" | "mark" | "balance";
export type Ask =
  | "account"
  | "columns"
  | "dayFirst"
  | "decimal"
  | "unsignedIs"
  | "kinds" // instead of "unsignedIs", if the file names the kind of each payment
  | "feeInside"
  | "accountType"
  | "sameElsewhere"
  | "year"
  | "amountColumn" // answered in `columns.amount`
  | "otherCurrency"
  | "totalRows"
  | "takenBack"
  | "afterBalance";
/** The user's answers for one file. */
export type Choices = {
  columns?: Partial<Record<ColumnUse, number>>;
  dayFirst?: boolean;
  /** "26-03-02" is 2 March 2026. */
  yearFirst?: boolean;
  decimal?: "." | ",";
  unsignedIs?: Direction;
  /** By `ReadFile.kinds`, in small letters. */
  kinds?: Record<string, Direction>;
  /** The amount contains the fee beside it. */
  feeInside?: boolean;
  /** What the statement is, though the account isn't. */
  statementIs?: "card" | "bank";
  /** The payments belong to this account, though another one has the same. */
  alsoHere?: boolean;
  year?: number;
  /** Rows that name another currency: their amounts are in the account's currency, or leave them out. */
  otherCurrency?: "same" | "skip";
  totalRows?: "import" | "skip";
  /** Rows that the file calls reversed or refunded. */
  takenBack?: "import" | "skip";
  /** Positions of the rows that weren't in the typed balance yet, from `sameDay`. A position counts
   * all rows of the file from 0, before pending, foreign or total rows are left out. */
  afterBalance?: number[];
};
export type Problem = { problem: { code: string; text: string } };
export type ReadFile = {
  problem: null;
  /** The file holds only pictures and was read by text recognition. */
  scan?: true;
  file: string;
  account: string | null;
  currency: string | null;
  /** From a remembered layout, while `asks` has "account". */
  suggestedAccountId: number | null;
  columns: string[];
  unusedColumns: number[];
  sample: string[][];
  /** How the file was read: the user's answers and what zanto found. */
  choices: Choices;
  /** Remembered for this account; for `forget_layout`. */
  layoutId: number | null;
  asks: Ask[];
  /** What the questions are about. */
  amountColumns: number[];
  otherCurrencies: string[];
  totalRows: PrintedRow[];
  takenBackRows: PrintedRow[];
  /** With "unsignedIs": a row that says neither in nor out. */
  unsignedRow: PrintedRow | null;
  /** With "kinds": what each payment without a sign is, with one of them. */
  kinds: { kind: string; row: PrintedRow }[];
  /** With "feeInside". */
  feeRow: { row: PrintedRow; fee: number } | null;
  /** With "dayFirst": what can stand first. */
  dateOrders: ("day" | "month" | "year")[];
  /** With "accountType". */
  looksLike: "card" | "bank" | null;
  /** With "sameElsewhere": the account that has these payments. */
  sameIn: string | null;
  /** With "decimal": an amount as printed, "640.000". */
  unclearAmount: string | null;
  /** `position`: as in `Choices.afterBalance`. */
  sameDay: { date: string; balance: number; rows: (PrintedRow & { position: number })[] } | null;
  /** null while `asks` has something. */
  result: {
    status: "verified" | "unverified" | "held";
    start: string;
    end: string;
    moneyIn: number;
    moneyOut: number;
    opening: number | null;
    openingConfirmed: boolean;
    closing: number | null;
    break: Break | null;
    /** All of them. */
    rows: PrintedRow[];
    /** Pending, left out. */
    pending: number;
    /** Rows that don't change the balance, because they are not after its day. */
    beforeBalance: number;
    /** What else to know about the reading, as sentences. */
    notes: string[];
  } | null;
};
export type Preview = Problem | ReadFile;
export type Imported = {
  change: number | null;
  statementId: number;
  status: StatementStatus;
  added: number;
  alreadyThere: number;
  categorized: number;
  toReview: number;
  /** Another file of these days that ends with the same balance, while the account doesn't agree with
   * it: very probably the same payments. */
  sameEndAs: string | null;
};
/** `imported` is null if the file still asks something: then nothing was stored. */
export type ImportAnswer = Problem | (ReadFile & { imported: Imported | null });
/** Below 0: owed, also on a card. The page turns the sign. */
export type Balances = { opening: number; closing: number };

/** "same": `first` stays. "transfer": out, then in. `otherTyped`: only on a question about a typed
 * payment (`first`) that is in a transfer; true if no statement holds the other side either. */
export type Match = { id: number; kind: "same" | "transfer"; reason: "near" | "conflict" | "transfer" | "statement" | "missing"; first: Tx; second: Tx; otherTyped?: boolean };
/** `count`: payments it changed. Ask before undoing an import, or more than 20. */
export type Change = { id: number; label: string; by: "user" | "ai"; time: string; count: number; import: boolean };

// ── Finance queries and actions, by name ─────────────────────────────────────

type None = Record<never, never>;
export type FinanceQueries = {
  /** Newest first. `total` and `sums` are for all found rows, not only this part. `limit` has no
   * maximum. */
  transactions: {
    args: { filter: TxFilter; offset: number; limit: number };
    answer: { rows: Tx[]; total: number; sums: Sum[]; quality: Quality };
  };
  overview: { args: { month?: string; currency?: string }; answer: Overview };
  /** `on`: the balances at the end of that day instead of today. */
  accounts: { args: { on?: string }; answer: AccountTotals & { quality: Quality } };
  budgets: {
    args: { month: string };
    /** `suggestions`: the average of the last 3 full months, for categories without a budget. */
    answer: { budgets: Budget[]; suggestions: { category: string; currency: string; amount: number }[]; quality: Quality };
  };
  goals: { args: None; answer: { goals: Goal[] } };
  categories: { args: None; answer: { categories: Category[] } };
  /** `shops`: for "Sort by shop", the largest total first. */
  rules: { args: None; answer: { rules: Rule[]; shops: Shop[] } };
  subscriptions: { args: None; answer: { subscriptions: Subscription[]; totals: Money[] } };
  /** Held ones first, then the newest. */
  statements: { args: None; answer: { statements: StatementInfo[] } };
  statement: { args: { id: number }; answer: Statement };
  /** The straightened page of a scan, as a data URL. */
  scan_page: { args: { id: number; page: number }; answer: { image: string; width: number; height: number } };
  reviews: { args: None; answer: { matches: Match[]; quality: Quality } };
  /** The 50 newest. */
  changes: { args: None; answer: { changes: Change[] } };
  /** `currency` is null until the user has chosen one. */
  money_settings: { args: None; answer: { currency: string | null; monthlyIncome: number | null } };
};

export type TxFields = {
  accountId: number;
  direction: Direction;
  name: string;
  amount: number;
  date: string;
  note?: string;
  category?: string | null;
};
type RowFields = { date: string; description: string; amount: number; direction: Direction };
type Ids = { ids: number[] };
type Id = { id: number };
export type FinanceActions = {
  /** Without a category, a rule may fill it. */
  add_transaction: TxFields;
  update_transaction: Id & { set: Partial<TxFields> };
  /** One side of a transfer: both go. */
  delete_transactions: Ids;
  set_category: Ids & { category: string | null };
  set_excluded: Ids & { value: Tx["excluded"] };
  /** `id`: a payment, here and in `unlink_transfer`. `otherAmount`: only if the currencies differ.
   * `accountId` also gives a payment marked earlier without another side one. */
  link_transfer: Id & ({ otherId: number } | { accountId: number; otherAmount?: number } | { outside: true });
  unlink_transfer: Id;
  /** `balance`: below 0 is owed, also on a card. The page turns the sign. */
  save_account: { id?: number; name: string; type: AccountType; currency: string; balance?: { amount: number; date: string } };
  close_account: Id;
  reopen_account: Id;
  delete_account: Id;
  use_statement_balance: { accountId: number };
  /** null removes it. */
  save_rate: { from: string; rate: number | null };
  /** One budget per category and currency: replaces the limit. */
  save_budget: { category: string; currency: string; limit: number };
  delete_budget: Id;
  save_goal: { id?: number; name: string; kind: Goal["kind"]; accountId: number; target: number; targetDate: string | null };
  delete_goal: Id;
  /** The type can't change later. */
  save_category: { name: string; type: Category["type"] } | { id: number; name: string };
  merge_category: Id & { intoId: number };
  delete_category: Id;
  /** The same text again replaces the category. `alsoOlder`: also change older payments. */
  save_rule: { id?: number; contains: string; category: string; alsoOlder: boolean };
  delete_rule: Id;
  remove_statement: Id;
  mark_checked: Id;
  /** `key`: from the question, gap or subscription (its `id`). "bill" is "This is a monthly
   * bill", with the id of the payment. */
  dismiss: { kind: "balance" | "gap" | "recurring" | "bill"; key: string };
  forget_layout: Id;
  fix_statement_row: Id & Partial<RowFields> & { ignored?: boolean };
  /** After the row `after`; null: as the first one. */
  add_statement_row: Id & { after: number | null } & RowFields;
  finish_statement: Id & { accept: boolean };
  discard_statement: Id;
  confirm_statement_row: Id;
  confirm_statement_balance: Id & { which: "opening" | "closing"; amount: number };
  confirm_matches: Ids;
  reject_matches: Ids;
  /** "Remove the typed one" of a "statement" or "missing" match. */
  remove_typed: Ids;
  undo: Ids;
  /** A new currency clears the income and the rates. */
  save_money_settings: { currency?: string; monthlyIncome?: number | null };
};

/** What an action answers besides `change`. */
export type FinanceAnswers = {
  /** `beforeBalance`: not after the day of the known balance, so the balance stays. */
  add_transaction: { id: number; beforeBalance: boolean };
  /** `count`: payments changed. */
  update_transaction: { count: number };
  delete_transactions: { count: number };
  set_excluded: { count: number };
  /** `deposit`: the other side was put on a deposit or investment. `balance` is today's, null
   * while none is typed. `coveredBy`: the typed day that has the transfer already. */
  link_transfer: { deposit?: { id: number; name: string; currency: string; balance: number | null; coveredBy: string | null } };
  /** `removedFrom`: the side of this deposit or investment was removed with the transfer. */
  unlink_transfer: { removedFrom?: { id: number; name: string } };
  /** `offer`: "Always for this shop? 23 more payments." */
  set_category: { count: number; offer: { shop: string; name: string; more: number } | null };
  save_account: { id: number };
  save_goal: { id: number };
  save_category: { id: number };
  /** `older`: payments that `alsoOlder` changed, or would change. */
  save_rule: { id: number; older: number };
  fix_statement_row: { statement: Statement };
  add_statement_row: { statement: Statement };
  confirm_statement_row: { statement: Statement };
  confirm_statement_balance: { statement: Statement };
  finish_statement: Omit<Imported, "change">;
  /** Later changes that must be undone too. If there are any, nothing was undone. */
  undo: { blockedBy: Change[] };
};
/** `change`: its id for `undo`; null if nothing changed. */
export type ActionAnswer<K extends keyof FinanceActions> = { change: number | null } & (K extends keyof FinanceAnswers
  ? FinanceAnswers[K]
  : unknown);

// ── The assistant ────────────────────────────────────────────────────────────
// The same types as in `zanto-core`: `chat/types.rs`, `ask.rs`, `models/mod.rs`.

export type Provider = "ollama" | "anthropic" | "openai" | "gemini" | "server";
export type ModelInfo = {
  name: string;
  /** In tokens. null: the provider doesn't say, here and below. */
  window: number | null;
  tools: boolean | null;
  images: boolean | null;
  sizeBytes: number | null;
  /** Ollama runs it on its own servers. */
  remote: boolean;
};
export type ErrorCode =
  | "not_running"
  | "no_model"
  | "bad_key"
  | "no_credit"
  | "busy"
  | "offline"
  | "too_long"
  | "refused"
  | "timeout"
  | "empty"
  | "needs_consent"
  | "other";
/** `detail`: only for "Details". */
export type ChatError = { code: ErrorCode; provider: Provider | null; detail: string };

/** `seconds`: until the answer began. */
export type ModelTest = {
  ok: boolean;
  problem: ChatError | null;
  window: number | null;
  tools: boolean | null;
  images: boolean | null;
  seconds: number;
};

/** `path`: a picked file. `fileId`: a stored picture. */
export type Attachment = {
  path?: string;
  fileId?: number;
  name: string;
  size: number;
  isImage: boolean;
  /** The user lets the assistant read this bank statement. */
  asStatement?: "read";
};

/** What zanto adds to a card that the tool `report` drew (origin "app"). A card that the
 * assistant made has none of it. */
export type Drawn = {
  /** null: a table with several currencies. */
  currency?: string | null;
  /** The rows behind it, for "Open". */
  filter?: TxFilter | null;
  /** The query as zanto ran it. */
  report?: {
    show: "spending" | "income" | "balances" | "budgets";
    by: "category" | "month" | "account" | "shop";
    from: string;
    to: string;
    /** Two months compared. */
    months: [string, string] | null;
    only: { category: string } | { account: string } | { shop: string } | null;
    as: "chart" | "table" | "number" | null;
  };
  /** Of a block with one column. null: unknown. */
  total?: number | null;
  /** `YYYY-MM` of the months shown, if it is by month. */
  months?: string[];
  /** Lines below the block. They hold no amounts. */
  notes?: string[];
  /** What is in other currencies and not in the block. */
  also?: { currency: string; amount: number }[];
  /** What may still change the numbers. */
  doubts?: string[];
  /** Of a chart with "All others": every row, at most 500. */
  all?: { labels: string[]; series: { name: string; values: (number | null)[] }[]; note?: string };
  /** `filter` finds exactly the rows. None: the block was saved before this was said. */
  exactRows?: boolean;
  /** A name that the block has cut, and the whole of it. */
  full?: Record<string, string>;
};

/** What `data` of a card holds. The last three come only from zanto itself. */
export type BlockData = {
  /** `money`: the column holds amounts, in its `currency`, else the row's, else the block's. */
  table: { columns: { key: string; label: string; align?: "left" | "right"; money?: boolean; currency?: string }[]; rows: Record<string, string | number | null>[] } & Drawn;
  /** `flat`: bars lie, one name each. */
  chart: { type: "line" | "bar" | "area" | "pie"; labels: string[]; series: { name: string; values: (number | null)[] }[]; flat?: boolean } & Drawn;
  metric: { items: { label: string; value: string | number; note?: string }[] } & Drawn;
  list: { items: string[] };
  facts: { items: { label: string; value: string | number }[] };
  /** Markdown. */
  text: string;
  html: string;
  month_summary: {
    month: string;
    currency: string;
    income: number;
    spent: number;
    net: number;
    previous: { month: string; income: number; spent: number; net: number } | null;
    categories: { name: string; amount: number; previous: number }[];
    quality: Quality;
  };
  /** `rows`: the first 20 of `total`. `filter` opens the page with all of them. */
  transactions: { filter: TxFilter; rows: Tx[]; total: number; sums: Sum[]; quality: Quality };
  /** `operationId`: for "Undo". */
  change: { operationId: number; text: string };
};
export type BlockKind = keyof BlockData;
export type Block = {
  [K in BlockKind]: {
    kind: K;
    title: string;
    data: BlockData[K];
    origin: "app" | "assistant";
    asOf?: string;
    hasFinance: boolean;
    /** Open it beside the chat. */
    side?: boolean;
  };
}[BlockKind];

export type ToolUse = { id: string; name: string; args: Record<string, unknown>; ok: boolean; text: string };
/** `text`: only for "remark", a line that zanto adds. */
export type Notice = {
  kind: "summarized" | "summary_failed" | "loading_model" | "trying_again" | "waiting_for_another_chat" | "remark";
  text?: string;
};
/** A page the assistant opens, with names as the user knows them. */
export type PageLink = {
  page: "overview" | "transactions" | "accounts" | "budgets" | "import" | "categories";
  filter?: { month?: string; text?: string; category?: string; account?: string };
};
/** A button under the last answer. "app": a click sends `text`, or opens `page`. "assistant":
 * a click only puts `text` into the ask box. */
export type NextStep = { text: string; from: "app" | "assistant"; page?: PageLink };

/** A question, or one part of an answer: the text before some steps, and those steps. Parts of
 * one answer have the same `turnId`. */
export type Msg = {
  id: number;
  role: "user" | "assistant";
  text: string;
  /** It can't be read any more. */
  broken: boolean;
  turnId: string | null;
  state: "done" | "stopped" | "failed";
  error: ChatError | null;
  attachments: Attachment[];
  thinking: string;
  tools: ToolUse[];
  blocks: Block[];
  notices: Notice[];
  nextSteps: NextStep[];
};
export type ChatInfo = {
  id: string;
  title: string;
  /** Seconds since 1970. */
  updatedAt: number;
  archived: boolean;
  state: "idle" | "running" | "waiting" | "needs_you" | "failed";
  /** null: the model of the settings. */
  provider: Provider | null;
  model: string | null;
  /** An id of `listSkills`. */
  skill: string | null;
  sawFinance: boolean;
};
/** `context`: how full the model's window was with the last request, in percent. */
export type Usage = { inputTokens: number; outputTokens: number; estimated: boolean; context: number };

export type TurnEvent = { chatId: string; turnId: string } & (
  | { type: "turn_started" }
  | { type: "turn_text"; text: string }
  | { type: "turn_text_dropped" }
  | { type: "turn_thinking"; text: string }
  | { type: "turn_tool"; id: string; name: string; args: Record<string, unknown> }
  | { type: "turn_tool_done"; id: string; ok: boolean; text: string }
  | { type: "turn_block"; block: Block }
  | ({ type: "turn_notice" } & Notice)
  | { type: "turn_next_steps"; steps: NextStep[] }
  | { type: "turn_ended"; state: Msg["state"]; error?: ChatError; usage: Usage }
);
const TURN_EVENTS: TurnEvent["type"][] = [
  "turn_started",
  "turn_text",
  "turn_text_dropped",
  "turn_thinking",
  "turn_tool",
  "turn_tool_done",
  "turn_block",
  "turn_notice",
  "turn_next_steps",
  "turn_ended",
];

export type Field = {
  name: string;
  label: string;
  kind: "text" | "number" | "date" | "choice";
  required: boolean;
  /** Only for "choice". */
  options: string[];
  /** What the field starts with. */
  value?: string;
};
/** `chatId`: null if no chat caused it. `waiting`: how many more wait behind it. */
export type ChatQuestion = { id: string; chatId: string | null; turnId: string | null; waiting: number } & (
  | {
      kind: "file";
      tool: string;
      access: "read" | "change";
      path: string;
      /** What "Always" would cover. */
      folder: string;
      canAlways: boolean;
      /** Only for "change". `old` is null for a new file. */
      preview: { old: string | null; new: string } | null;
    }
  | { kind: "site"; url: string; host: string }
  | { kind: "command"; command: string; folder: string }
  | { kind: "confirm"; text: string; yes: string; no: string }
  /** "box": in place of the ask box. "inline": a card in the answer. */
  | { kind: "form"; title: string; fields: Field[]; place: "box" | "inline" }
);
/** File: once, chat, always. Site: chat, always. Command: run. Confirm: yes. Form: the fields
 * by name. */
export type AskAnswer = "once" | "chat" | "always" | "run" | "yes" | "no" | Record<string, string | number | null>;

export type Skill = { id: string; name: string; place: "own" | "folder"; path: string };
/** `version`: send it back with `writeSkill`. */
export type SkillText = Skill & { text: string; version: string };
export type ProjectContent = { name: string; skills: string[]; settings: string[] };
/** For "Sort by shop". */
export type Suggestion = { shop: string; category: string };

export type LibraryKind = Exclude<BlockKind, "month_summary" | "transactions" | "change">;
export type LibraryItem = {
  id: number;
  title: string;
  kind: LibraryKind;
  origin: "app" | "assistant";
  asOf: string | null;
  updatedAt: number;
  hasFinance: boolean;
  chatId: string | null;
};
/** `data`: base64. */
export type Picture = { mime: string; data: string };
export type FileCopy = { path: string; copy: string; time: string };

// ── Base ─────────────────────────────────────────────────────────────────────

export type Area = "finance" | "library" | "chats" | "settings";
export type Copy = { name: string; date: string; bytes: number };
export type StartState = {
  state: "ok" | "damaged" | "newer" | "locked" | "no_space";
  /** For the user, also with "ok": why the data can't be opened, or that a restore failed. */
  message: string | null;
  path: string;
  backups: Copy[];
  settings: "ok" | "damaged" | "newer";
  oldDataCopy: string | null;
};
export type Look = {
  theme: "system" | "light" | "dark";
  density: "compact" | "normal" | "relaxed";
  hideAmounts: boolean;
  remindBackup: boolean;
};
export type Tuning = {
  temperature: number | null;
  max_tokens: number | null;
  top_p: number | null;
  seed: number | null;
  thinking: boolean | null;
  stop: string[];
};
export type ContextFolder = { path: string; on: boolean };
export type Settings = Look & {
  lastBackup: string | null;
  /** On without a model: not set up yet. */
  assistant: { on: boolean; provider: Provider | null; model: string | null };
  /** `online`: what is sent there leaves this computer. */
  providers: Record<Provider, { address: string | null; window: number | null; keySaved: boolean; online: boolean; host: string | null }>;
  /** Keys that come from the environment: they can't be changed here. */
  envKeys: Provider[];
  /** Online services that may see finance data. */
  financeConsent: Provider[];
  tuning: Tuning;
  commandsEnabled: boolean;
  folders: string[];
  sites: string[];
  /** `trusted` null: not asked yet. */
  projectFolder: { path: string; trusted: boolean | null } | null;
  contextFolders: ContextFolder[];
  notifications: boolean;
  showContext: boolean;
  lastSkill: string | null;
};
export type FilePurpose = "statement" | "attach";
/** The last two are only found out for "attach". */
export type PickedFile = { path: string; name: string; size: number; isImage: boolean; statement: boolean };
export type BackupInfo = { id: string; date: string; accounts: number; transactions: number; chats: number };

type StatementArgs = [
  path: string,
  accountId: number | null,
  choices: Choices,
  password: string | null,
  balances: Balances | null,
];

// Everything the window asks of Rust. Nothing else imports `@tauri-apps`.
export const ipc = {
  startState: () => invoke<StartState>("start_state"),
  startEmpty: () => invoke<null>("start_empty"),
  resetSettings: () => invoke<null>("reset_settings"),
  closeOldDataNotice: () => invoke<null>("close_old_data_notice"),
  getSettings: () => invoke<Settings>("get_settings"),
  setLook: (look: Partial<Look>) => invoke<Settings>("set_look", look),
  about: () => invoke<{ version: string }>("about"),
  checkUpdate: () => invoke<{ newer: { version: string; url: string } | null }>("check_update"),
  openUrl: (url: string) => invoke<null>("open_url", { url }),
  /** The app, else its website. True: the app. */
  openOllama: () => invoke<boolean>("open_ollama"),
  showInFinder: (path: string) => invoke<null>("show_in_finder", { path }),

  // null: the user closed the file dialog.
  makeBackup: () => invoke<{ path: string } | null>("make_backup"),
  inspectBackup: () => invoke<BackupInfo | null>("inspect_backup"),
  restoreBackup: (id: string, typed: string) => invoke<null>("restore_backup", { id, typed }),
  deleteEverything: (typed: string, keepCopy: boolean) => invoke<null>("delete_everything", { typed, keepCopy }),
  listCopies: () => invoke<Copy[]>("list_copies"),
  deleteCopy: (name: string) => invoke<null>("delete_copy", { name }),

  // Rust reads only files that were chosen here, or dropped on the window and accepted.
  pickFiles: (purpose: FilePurpose = "statement") => invoke<PickedFile[]>("pick_files", { purpose }),
  acceptDropped: (paths: string[], purpose: FilePurpose = "statement") =>
    invoke<PickedFile[]>("accept_dropped", { paths, purpose }),
  onFileDrop: (onDrop: (paths: string[]) => void): Promise<UnlistenFn> =>
    getCurrentWebviewWindow().onDragDropEvent((e) => {
      if (e.payload.type === "drop") onDrop(e.payload.paths);
    }),

  financeQuery: <K extends keyof FinanceQueries>(
    name: K,
    ...[args]: None extends FinanceQueries[K]["args"] ? [args?: FinanceQueries[K]["args"]] : [args: FinanceQueries[K]["args"]]
  ) => invoke<FinanceQueries[K]["answer"]>("finance_query", { name, args: args ?? {} }),
  financeAction: <K extends keyof FinanceActions>(name: K, args: FinanceActions[K]) =>
    invoke<ActionAnswer<K>>("finance_action", { name, args }),
  financeExport: (filter: TxFilter) => invoke<{ path: string } | null>("finance_export", { filter }),
  /** Stops reading scanned files, at the next page. */
  cancelScan: () => invoke<null>("cancel_scan"),
  // The password is used once and never stored. `balances`: typed from the paper statement.
  previewStatement: (...[path, accountId, choices, password, balances]: StatementArgs) =>
    invoke<Preview>("preview_statement", { path, accountId, choices, password, balances }),
  importStatement: (...[path, accountId, choices, password, balances]: StatementArgs) =>
    invoke<ImportAnswer>("import_statement", { path, accountId, choices, password, balances }),

  /** Answers at once; the answer comes with `onTurn`. chatId null: a new chat. */
  /** `skill`: only for a new chat. Left out: the one used last; "": none. */
  sendMessage: (chatId: string | null, text: string, attachments: Attachment[] = [], lookingAt: object | null = null, skill?: string) =>
    invoke<{ chatId: string; turnId: string }>("send_message", { chatId, text, attachments, lookingAt, skill }),
  /** turnId null: nothing started, because the answer had changed something. Then ask, and call
   * again with "undo" or "keep". */
  retryTurn: (chatId: string, changes: "undo" | "keep" | null = null) =>
    invoke<{ turnId: string | null; changes: number; canUndo: boolean }>("retry_turn", { chatId, changes }),
  stopTurn: (chatId: string) => invoke<null>("stop_turn", { chatId }),
  /** The newest first. */
  listChats: (a: { archived: boolean; search?: string; offset: number; limit: number }) =>
    invoke<{ chats: ChatInfo[]; total: number }>("list_chats", a),
  /** The newest messages, or those before the message `before`. The oldest comes first. */
  readChat: (chatId: string, before: number | null, limit: number) =>
    invoke<{ messages: Msg[]; hasMore: boolean }>("read_chat", { chatId, before, limit }),
  /** An empty `skill` takes it away. */
  updateChat: (chatId: string, set: { title?: string; archived?: boolean; provider?: Provider; model?: string; skill?: string }) =>
    invoke<ChatInfo>("update_chat", { chatId, ...set }),
  deleteChat: (chatId: string) => invoke<null>("delete_chat", { chatId }),
  restoreChat: (chatId: string) => invoke<null>("restore_chat", { chatId }),
  answer: (id: string, value: AskAnswer) => invoke<null>("answer", { id, value }),
  suggestCategories: (statementId: number | null = null) => invoke<Suggestion[]>("suggest_categories", { statementId }),
  onTurn: async (onEvent: (event: TurnEvent) => void): Promise<UnlistenFn> => {
    const stops = await Promise.all(TURN_EVENTS.map((name) => listen<TurnEvent>(name, (e) => onEvent(e.payload))));
    return () => stops.forEach((stop) => stop());
  },
  onAsk: (onAsk: (ask: ChatQuestion) => void): Promise<UnlistenFn> => listen<ChatQuestion>("ask", (e) => onAsk(e.payload)),
  /** Answered, or its answer was stopped. */
  onAskClosed: (onClosed: (id: string) => void): Promise<UnlistenFn> =>
    listen<{ id: string }>("ask_closed", (e) => onClosed(e.payload.id)),
  onOpenPage: (onOpen: (link: PageLink & { chatId: string }) => void): Promise<UnlistenFn> =>
    listen<PageLink & { chatId: string }>("open_page", (e) => onOpen(e.payload)),

  // `key` and `address`: typed, not saved yet.
  listModels: (provider: Provider, key: string | null = null, address: string | null = null) =>
    invoke<{ models: ModelInfo[]; problem: ChatError | null; online: boolean; host: string | null }>("list_models", { provider, key, address }),
  testModel: (provider: Provider, model: string, key: string | null = null, address: string | null = null) =>
    invoke<ModelTest>("test_model", { provider, model, key, address }),
  /** Answers when the download has ended. */
  pullModel: (model: string) => invoke<null>("pull_model", { model }),
  cancelPull: () => invoke<null>("cancel_pull"),
  /** In bytes. */
  onPullProgress: (onProgress: (p: { model: string; done: number; total: number }) => void): Promise<UnlistenFn> =>
    listen<{ model: string; done: number; total: number }>("pull_progress", (e) => onProgress(e.payload)),

  setAssistant: (on: boolean, provider: Provider | null, model: string | null) =>
    invoke<Settings>("set_assistant", { on, provider, model }),
  setTuning: (tuning: Tuning) => invoke<Settings>("set_tuning", { tuning }),
  setProviderOptions: (provider: Provider, set: { address?: string; window?: number; financeConsent?: boolean; noTools?: string[] }) =>
    invoke<Settings>("set_provider_options", { provider, ...set }),
  setKey: (provider: Provider, key: string) => invoke<Settings>("set_key", { provider, key }),
  clearKey: (provider: Provider) => invoke<Settings>("clear_key", { provider }),
  /** The user chooses it in the system dialog. */
  pickFolder: (purpose: "read" | "project" | "context") => invoke<Settings>("pick_folder", { purpose }),
  /** What stays: this can only take away. */
  setFolders: (folders: string[], sites: string[]) => invoke<Settings>("set_folders", { folders, sites }),
  setAdvanced: (set: {
    commandsEnabled?: boolean;
    showContext?: boolean;
    notifications?: boolean;
    contextFolders?: ContextFolder[];
    removeProjectFolder?: boolean;
  }) => invoke<Settings>("set_advanced", set),
  readProjectFolder: () => invoke<ProjectContent | null>("read_project_folder"),
  trustProjectFolder: (trusted: boolean) => invoke<Settings>("trust_project_folder", { trusted }),

  listSkills: () => invoke<Skill[]>("list_skills"),
  readSkill: (id: string) => invoke<SkillText>("read_skill", { id }),
  /** id null: a new one. A new name renames it. `changedOutside`: nothing was written. */
  writeSkill: (id: string | null, name: string, text: string, version: string | null) =>
    invoke<{ id: string; version: string; changedOutside: boolean }>("write_skill", { id, name, text, version }),
  deleteSkill: (id: string) => invoke<null>("delete_skill", { id }),
  restoreSkill: (id: string) => invoke<null>("restore_skill", { id }),

  listLibrary: (a: { search?: string; kind?: LibraryKind; offset: number; limit: number }) =>
    invoke<{ items: LibraryItem[]; total: number }>("list_library", a),
  readLibrary: (id: number) => invoke<LibraryItem & { content: unknown }>("read_library", { id }),
  saveLibrary: (item: Pick<LibraryItem, "title" | "kind" | "origin" | "asOf" | "chatId"> & { content: unknown }) =>
    invoke<LibraryItem>("save_library", item),
  renameLibrary: (id: number, title: string) => invoke<null>("rename_library", { id, title }),
  deleteLibrary: (id: number) => invoke<null>("delete_library", { id }),
  restoreLibrary: (id: number) => invoke<null>("restore_library", { id }),
  exportLibrary: (id: number) => invoke<{ path: string } | null>("export_library", { id }),
  readPicture: (from: { fileId: number } | { path: string }) => invoke<Picture>("read_picture", from),
  savePicture: (picture: Picture) => invoke<{ fileId: number }>("save_picture", picture),

  /** For "@": files in the allowed folders whose name holds `typed`, as full paths. At most 20. */
  listFiles: (typed: string) => invoke<string[]>("list_files", { typed }),
  openPath: (path: string) => invoke<null>("open_path", { path }),
  whichExist: (paths: string[]) => invoke<string[]>("which_exist", { paths }),
  loadRemoteImage: (url: string, from: { chatId?: string; libraryId?: number }) =>
    invoke<Picture>("load_remote_image", { url, ...from }),
  listChangedFiles: () => invoke<FileCopy[]>("list_changed_files"),

  /** Sent by Rust after each change, whoever made it. */
  onDataChanged: (onChange: (areas: Area[]) => void): Promise<UnlistenFn> =>
    listen<{ areas: Area[] }>("data_changed", (e) => onChange(e.payload.areas)),
};
