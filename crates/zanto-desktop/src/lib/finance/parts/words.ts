import type { Account, AccountType, Budget, StatementInfo } from "$lib/ipc";

/** "1 payment", "1,204 payments". */
export const some = (n: number, one: string, many = `${one}s`) => `${n.toLocaleString()} ${n === 1 ? one : many}`;

/** Rust's reasons come without a capital and a full stop. */
export const sentence = (text: string) => text.charAt(0).toUpperCase() + text.slice(1).replace(/([^.!?])$/, "$1.");

export const NO_CATEGORY = "No category";

export const ACCOUNT_TYPES: Record<AccountType, string> = {
  checking: "Bank account",
  savings: "Savings",
  credit: "Credit card",
  cash: "Cash",
  investment: "Investments",
};

/** Next to a total: which balances in it nobody knows. "": all are known. */
export function notExact(accounts: Account[], currency?: string): string {
  const unknown = accounts.filter((a) => a.balanceDate === null && (!currency || a.currency === currency));
  if (!unknown.length) return "";
  return `Not exact: ${unknown.length === 1 ? `the balance of ${unknown[0].name} is` : `the balances of ${unknown.length} accounts are`} unknown`;
}

export const statementState = (s: Pick<StatementInfo, "status" | "checked">) =>
  s.status === "verified" ? "Balance checked"
  : s.status === "held" ? "Doesn't add up"
  : s.checked ? "Checked by you"
  : s.status === "accepted" ? "Accepted by you"
  : "Not checked";

/** Nobody has compared its payments with the paper yet. */
export const unchecked = (s: Pick<StatementInfo, "status" | "checked">) => !s.checked && (s.status === "unverified" || s.status === "accepted");

/** From 80 % on it is almost used. */
export function budgetState(b: Pick<Budget, "spent" | "limit">) {
  const used = b.spent / b.limit;
  return used > 1 ? ({ tone: "over", word: "over", text: "text-destructive-soft-foreground" } as const)
    : used >= 0.8 ? ({ tone: "almost", word: "almost used", text: "text-warning-soft-foreground" } as const)
    : ({ tone: "plain", word: "", text: "" } as const);
}
