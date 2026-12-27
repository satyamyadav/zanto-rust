import { ipc, type BackupInfo } from "$lib/ipc";
import { day } from "$lib/format";
import { confirm } from "$lib/stores/confirm.svelte";

const count = (n: number, one: string) => `${n.toLocaleString()} ${one}${n === 1 ? "" : "s"}`;

const question = (b: BackupInfo) => ({
  title: `Restore the backup of ${day(b.date)}?`,
  body:
    `It holds ${count(b.accounts, "account")} and ${count(b.transactions, "transaction")}, and replaces everything ` +
    "that is in zanto now. zanto keeps what is there now as a copy, then starts again.",
  action: "Restore",
  destructive: true,
  word: "restore",
});

/** Lets the user choose a backup and confirm it. true: zanto starts again now. */
export async function restore(): Promise<boolean> {
  const backup = await ipc.inspectBackup();
  if (!backup || !(await confirm(question(backup)))) return false;
  await ipc.restoreBackup(backup.id, "restore");
  return true;
}
