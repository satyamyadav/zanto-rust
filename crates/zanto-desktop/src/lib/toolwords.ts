// The steps of an answer in plain words. A test fails if a tool has none.
import type { ToolUse } from "./ipc";

type Args = Record<string, unknown>;
const name = (path: unknown) => String(path ?? "").split("/").filter(Boolean).pop() ?? "a file";
const count = (text: string) => Number(/"total":\s*(\d+)/.exec(text)?.[1] ?? /^(\d+) payments?/.exec(text)?.[1] ?? NaN);
const payments = (n: number) => (n === 1 ? "1 payment" : `${n} payments`);

/** What a step that changes something is doing: it claims the change only once it is done. */
const DOING: Record<string, (args: Args) => string> = {
  write_file: (a) => `Writing ${name(a.path)}`,
  edit_file: (a) => `Changing ${name(a.path)}`,
  run_command: () => "Running a command",
  save_document: () => "Saving to the Library",
  add_transaction: () => "Adding a payment",
  add_transfer: () => "Adding a transfer",
  change_transactions: () => "Changing payments",
  delete_transactions: () => "Deleting payments",
  add_category: () => "Adding a category",
  add_rule: () => "Adding a rule",
  save_account: () => "Saving an account",
  set_budget: () => "Setting a budget",
  set_goal: () => "Setting a goal",
  answer_review: () => "Answering a question about your payments",
  import_statement: (a) => `Importing ${name(a.path)}`,
  undo_last: () => "Undoing a change",
};
const ASKED = ["write_file", "edit_file", "run_command"];

/** The user skipped the form, said no or stopped before it: that is no failure. */
export function declined(tool: Pick<ToolUse, "name" | "ok" | "text">) {
  if (tool.ok !== false || !DOING[tool.name]) return false;
  if (ASKED.includes(tool.name) && tool.text === "the user didn't allow it") return true;
  // A command that was stopped may have run in part.
  const stopped = tool.name !== "run_command" && /^stopped by the user/i.test(tool.text);
  // The words of the tools of Finance.
  return stopped || /^The user (skipped the form|said no)\./.test(tool.text);
}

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
  report: () => "Added up your numbers",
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

/** `ok` is missing while the step runs or waits for an answer. */
export function toolWords(tool: Pick<ToolUse, "name" | "args" | "text" | "ok">) {
  const args = tool.args ?? {};
  const doing = DOING[tool.name]?.(args);
  if (doing && tool.ok === undefined) return doing;
  if (doing && declined(tool)) return `Skipped: ${doing[0].toLowerCase()}${doing.slice(1)}`;
  return WORDS[tool.name]?.(args, tool.text) ?? "Did a step";
}
