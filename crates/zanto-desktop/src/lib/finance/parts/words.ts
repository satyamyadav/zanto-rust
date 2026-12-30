import { amount, day } from "$lib/format";
import type { Account, AccountType, Budget, FinanceAnswers, StatementInfo } from "$lib/ipc";
import { today } from "./days";

/** "1 payment", "1,204 payments". */
export const some = (n: number, one: string, many = `${one}s`) => `${n.toLocaleString()} ${n === 1 ? one : many}`;

const SMALL = "zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen".split(" ");
const TENS = "twenty thirty forty fifty sixty seventy eighty ninety".split(" ");
function wholeInWords(n: number): string {
  if (n < 20) return SMALL[n];
  if (n < 100) return TENS[Math.floor(n / 10) - 2] + (n % 10 ? `-${SMALL[n % 10]}` : "");
  const [size, name] = ([[1e9, "billion"], [1e6, "million"], [1000, "thousand"], [100, "hundred"]] as const).find(([s]) => n >= s)!;
  const rest = n % size;
  return `${wholeInWords(Math.floor(n / size))} ${name}${rest ? (rest < 100 ? " and " : " ") + wholeInWords(rest) : ""}`;
}
/** "640.000" is "six hundred and forty", or with "," for the decimals "six hundred and forty thousand". */
export function inWords(printed: string, decimal: "." | ","): string {
  const [whole, digits = ""] = printed.replace(decimal === "." ? /[^\d.]/g : /[^\d,]/g, "").split(decimal);
  return wholeInWords(Number(whole)) + (Number(digits) ? ` point ${[...digits].map((d) => SMALL[Number(d)]).join(" ")}` : "");
}

/** Rust's reasons come without a capital and a full stop. */
export const sentence = (text: string) => text.charAt(0).toUpperCase() + text.slice(1).replace(/([^.!?])$/, "$1.");

export const NO_CATEGORY = "No category";

export const ACCOUNT_TYPES: Record<AccountType, string> = {
  checking: "Bank account",
  savings: "Savings",
  credit: "Credit card",
  cash: "Cash",
  investment: "Deposit or investment",
};

/** A deposit or investment takes no payments: it has typed balances and its side of transfers. */
export const hasPayments = (a: { type: AccountType }) => a.type !== "investment";

/** Next to a total: which balances in it nobody knows. "": all are known. */
export function notExact(accounts: Account[], currency?: string): string {
  const unknown = accounts.filter((a) => a.balanceDate === null && (!currency || a.currency === currency));
  if (!unknown.length) return "";
  return `Not exact: ${unknown.length === 1 ? `the balance of ${unknown[0].name} is` : `the balances of ${unknown.length} accounts are`} unknown`;
}

/** Next to a total: which typed balances in it are old. "": none. */
export const oldBalances = (accounts: Account[], currency?: string) =>
  accounts
    .filter((a) => a.balanceOld && a.balanceDate && (!currency || a.currency === currency))
    .map((a) => `Includes ${a.name}, last typed on ${day(a.balanceDate!)}.`)
    .join(" ");

/** After a payment dated `date` was marked as a transfer, to or from a deposit or not. */
export function transferSaved(deposit: FinanceAnswers["link_transfer"]["deposit"], date: string): string {
  if (!deposit) return "Saved as a transfer. It counts neither as income nor as spending.";
  const { name, balance, coveredBy, currency } = deposit;
  if (balance === null) return `Saved as a transfer. Type the balance of ${name} once, and zanto counts from there.`;
  const value = amount(balance, currency, { code: true });
  if (coveredBy) return `Saved as a transfer. Your balance of ${day(coveredBy)} already has it, so ${name} stays ${value}. If not, change the balance.`;
  if (date > today()) return `Saved as a transfer. It is dated ${day(date)}, so ${name} is still ${value}. zanto counts it from that day.`;
  if (balance < 0) return `Saved as a transfer. ${name} is now ${value}. Type what is left in it, or close it.`;
  return `Saved as a transfer. ${name} is now ${value}.`;
}

export const statementState = (s: Pick<StatementInfo, "status" | "checked" | "scan">) =>
  s.scan ? (s.status === "held" ? "From a scan, to check" : "From a scan")
  : s.status === "verified" ? "Balance checked"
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
