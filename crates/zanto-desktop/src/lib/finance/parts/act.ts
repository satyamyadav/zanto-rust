import { ipc, type ActionAnswer, type FinanceActions, type Tx } from "$lib/ipc";
import { confirm } from "$lib/stores/confirm.svelte";
import { say } from "$lib/stores/toast.svelte";
import { some } from "./words";

/** More than this at once asks first. */
export const MANY = 20;

/** Takes changes back. false: the user decided against it. */
export async function undo(ids: number[], asked = false): Promise<boolean> {
  const { changes } = await ipc.financeQuery("changes");
  const mine = changes.filter((c) => ids.includes(c.id));
  const count = mine.reduce((n, c) => n + c.count, 0);
  if (!asked && mine.some((c) => c.import || c.count > MANY)) {
    const yes = await confirm({
      title: `Undo "${mine[0].label}"?`,
      body: `This changes ${some(count, "payment")}. You can't take the undo back.`,
      action: "Undo",
      destructive: true,
    });
    if (!yes) return false;
  }
  const { blockedBy } = await ipc.financeAction("undo", { ids });
  if (!blockedBy.length) return true;
  const later = blockedBy.map((c) => `"${c.label}"`);
  const yes = await confirm({
    title: "Undo the later changes too?",
    body: `This can only be undone together with what was changed after it: ${later.slice(0, 5).join(", ")}${later.length > 5 ? ` and ${later.length - 5} more` : ""}.`,
    action: `Undo all ${blockedBy.length + ids.length} changes`,
    destructive: true,
  });
  return yes && undo([...ids, ...blockedBy.map((c) => c.id)], true);
}

/** Does it, says so and offers Undo. Throws if it doesn't work: a sheet shows why. */
export async function act<K extends keyof FinanceActions>(
  name: K,
  args: FinanceActions[K],
  text: string | ((answer: ActionAnswer<K>) => string),
): Promise<ActionAnswer<K>> {
  const answer = await ipc.financeAction(name, args);
  const { change } = answer;
  if (change !== null) say(typeof text === "function" ? text(answer) : text, () => undo([change]));
  return answer;
}

/** The same outside a sheet: a line at the bottom says why it didn't work, and the answer is null. */
export async function tryAct<K extends keyof FinanceActions>(...args: Parameters<typeof act<K>>): Promise<ActionAnswer<K> | null> {
  try {
    return await act(...args);
  } catch (e) {
    say(String(e));
    return null;
  }
}

/** One category for some payments, with the question that many need. null: not done. */
export async function categorize(ids: number[], category: string | null) {
  const to = category ? `to ${category}` : "to no category";
  if (ids.length > MANY && !(await confirm({ title: `Move ${some(ids.length, "payment")} ${to}?`, action: `Change ${some(ids.length, "payment")}` }))) return null;
  return tryAct("set_category", { ids, category }, (a) => `${some(a.count, "payment")} moved ${to}`);
}

/** "Always use this category for this shop." */
export async function makeRule(rule: { contains: string; category: string; name: string }): Promise<boolean> {
  const { contains, category, name } = rule;
  const text = `${name} is always ${category} from now on`;
  const first = await tryAct("save_rule", { contains, category, alsoOlder: false }, text);
  if (!first?.older) return !!first;
  const older = some(first.older, "older payment");
  if (!(await confirm({ title: `Also change ${older}?`, body: `They have the same name. What you sorted yourself stays.`, action: `Change ${older}`, cancel: "Only new ones" }))) return true;
  const second = await tryAct("save_rule", { contains, category, alsoOlder: true }, "");
  if (second && second.change !== null) say(`${text}, with ${older}`, () => undo([first.change, second.change].filter((c) => c !== null)));
  return !!second;
}

export async function deletePayments(rows: Pick<Tx, "id">[], both = false) {
  const what = both ? "both sides" : some(rows.length, "payment");
  if (rows.length > MANY && !(await confirm({ title: `Delete ${what}?`, action: `Delete ${what}`, destructive: true }))) return null;
  return tryAct("delete_transactions", { ids: rows.map((r) => r.id) }, (a) => (both ? "Deleted both sides" : `Deleted ${some(a.count, "payment")}`));
}

/** As it is now. null: it is gone. shortcut: `transactions` can't look for an id, so this searches
 * by account, day and amount, and through everything if they changed. Until there is a query for one. */
export async function payment(t: Pick<Tx, "id" | "amount"> & { accountId?: number; date?: string }): Promise<Tx | null> {
  const filter = { min: t.amount, max: t.amount, from: t.date, to: t.date, ...(t.accountId !== undefined && { accountIds: [t.accountId] }) };
  for (const f of [filter, {}]) {
    const { rows } = await ipc.financeQuery("transactions", { filter: f, offset: 0, limit: 100_000 });
    const found = rows.find((r) => r.id === t.id);
    if (found) return found;
  }
  return null;
}
