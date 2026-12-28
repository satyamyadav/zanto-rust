// The steps of an answer in plain words. A test fails if a tool has none.
import type { ToolUse } from "./ipc";

type Args = Record<string, unknown>;
const name = (path: unknown) => String(path ?? "").split("/").filter(Boolean).pop() ?? "a file";
const count = (text: string) => Number(/"total":\s*(\d+)/.exec(text)?.[1] ?? /^(\d+) payments?/.exec(text)?.[1] ?? NaN);
const payments = (n: number) => (n === 1 ? "1 payment" : `${n} payments`);

/** `text` is the result: empty while the step runs. */
export const WORDS: Record<string, (args: Args, text: string) => string> = {
  list_directory: (a) => `Looked into ${name(a.path)}`,
  read_file: (a) => `Read ${name(a.path)}`,
  search_files: () => "Searched your files",
  write_file: (a) => `Wrote ${name(a.path)}`,
  edit_file: (a) => `Changed ${name(a.path)}`,
  read_document: (a) => `Read ${name(a.path)}`,
  fetch_url: (a) => `Opened ${URL.parse(String(a.url))?.host ?? "a web page"}`,
  run_command: () => "Ran a command",
  show: (a) => `Made a card${a.title ? `: ${a.title}` : ""}`,
  save_document: () => "Saved to the Library",
  list_saved: () => "Looked in the Library",
  read_saved: () => "Read something from the Library",
  suggest_next: () => "Suggested next steps",
  ask: () => "Asked you",
  open_page: () => "Opened a page",
  find_transactions: (_, t) => (Number.isNaN(count(t)) ? "Looked at your payments" : `Looked at ${payments(count(t))}`),
  finance_facts: () => "Looked up your finances",
  month_summary: () => "Summed up a month",
  list_reviews: () => "Looked for what needs you",
  add_transaction: () => "Added a payment",
  add_transfer: () => "Added a transfer",
  change_transactions: () => "Changed payments",
  delete_transactions: () => "Deleted payments",
  add_category: () => "Added a category",
  add_rule: () => "Added a rule",
  save_account: () => "Saved an account",
  set_budget: () => "Set a budget",
  set_goal: () => "Set a goal",
  answer_review: () => "Answered a question about your payments",
  import_statement: (a) => `Imported ${name(a.path)}`,
  undo_last: () => "Undid a change",
};

export const toolWords = (tool: Pick<ToolUse, "name" | "args" | "text">) =>
  WORDS[tool.name]?.(tool.args ?? {}, tool.text) ?? "Did a step";
