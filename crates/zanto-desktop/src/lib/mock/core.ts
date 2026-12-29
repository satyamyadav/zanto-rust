import type { Area, Copy, PickedFile, Settings, StartState } from "../ipc";
import * as assistant from "./assistant";
import * as chat from "./chat";
import { emit } from "./event";
import * as ledger from "./ledger";

// Tests set these before the page loads:
//   __mockEmpty  true: no data, as at a first start
//   __mockStart  parts of what `start_state` answers, for example {state: "damaged"}
//   __mockFiles  the paths the user picks in the file dialog
//   __mockNoOllamaApp  true: the Ollama app isn't installed
const test = globalThis as {
  __mockEmpty?: boolean; __mockStart?: Partial<StartState>; __mockFiles?: string[]; __mockNoOllamaApp?: boolean;
};
if (test.__mockEmpty) ledger.reset(true);

const DEFAULTS: Settings = {
  theme: "system", density: "normal", hideAmounts: false, remindBackup: true, lastBackup: null, ...assistant.DEFAULTS,
};
let settings: Settings = {
  ...DEFAULTS, ...assistant.given(),
  // Rust always names every provider.
  providers: { ...DEFAULTS.providers, ...assistant.given().providers },
};
let copies: Copy[] = [{ name: "before-update-2026-12-01-0900.db", date: "2026-12-01 09:00", bytes: 2_400_000 }];
const start = (): StartState => ({
  state: "ok", message: null, path: "/mock/zanto.db", backups: copies, settings: "ok", oldDataCopy: null, ...test.__mockStart,
});

// Like Rust: only these files are read.
const picked = new Set<string>();
const pick = (paths: string[]): PickedFile[] =>
  paths.map((path) => {
    picked.add(path);
    return {
      path, name: path.split("/").pop()!, size: 48_000, isImage: /\.(png|jpe?g)$/i.test(path), statement: /statement/i.test(path),
    };
  });
function onlyPicked<T extends { path: string }>(a: T): T {
  if (!picked.has(a.path)) throw "choose this file again: zanto only opens files you picked";
  return a;
}
function typed(word: string, text: string) {
  if (text !== word) throw `Type "${word}" to go on.`;
}

// One answer for each command in `generate_handler!`.
export const commands: Record<string, (args: any) => unknown> = {
  start_state: start,
  start_empty: () => {
    if (start().state !== "damaged") throw "Your data isn't damaged.";
    test.__mockStart = undefined;
    ledger.reset(true);
    return null;
  },
  reset_settings: () => {
    settings = { ...DEFAULTS };
    test.__mockStart = { ...test.__mockStart, settings: "ok" };
    return null;
  },
  close_old_data_notice: () => {
    test.__mockStart = { ...test.__mockStart, oldDataCopy: null };
    return null;
  },
  get_settings: () => settings,
  list_files: (a) =>
    ["/mock/Documents/notes.txt", "/mock/Documents/rent.pdf"].filter(
      (p) => settings.folders.some((f) => p.startsWith(`${f}/`)) && p.slice(p.lastIndexOf("/") + 1).includes(a.typed.toLowerCase()),
    ),
  cancel_scan: () => null,
  set_look: (look) => (settings = { ...settings, ...look }),
  about: () => ({ version: "1.0.0" }),
  check_update: () => ({ newer: null }),
  open_url: () => null,
  open_ollama: () => !test.__mockNoOllamaApp,
  show_in_finder: () => null,

  make_backup: () => {
    settings = { ...settings, lastBackup: ledger.TODAY };
    return { path: `/mock/zanto-${ledger.TODAY}.zantobackup` };
  },
  inspect_backup: () => ({ id: "backup-1", date: "2026-12-01", accounts: 3, transactions: 1204, chats: 0 }),
  // The real ones start zanto again.
  restore_backup: (a) => {
    typed("restore", a.typed);
    return null;
  },
  delete_everything: (a) => {
    typed("delete", a.typed);
    return null;
  },
  list_copies: () => copies,
  delete_copy: (a) => {
    copies = copies.filter((c) => c.name !== a.name);
    return null;
  },

  pick_files: () => pick(test.__mockFiles ?? []),
  accept_dropped: (a) => pick(a.paths),
  finance_query: (a) => ledger.financeQuery(a.name as never, a.args as never),
  finance_action: (a) => ledger.financeAction(a.name as never, a.args as never),
  finance_export: () => ({ path: "/mock/payments.csv" }),
  preview_statement: (a) => (ledger.previewStatement(onlyPicked(a))),
  import_statement: (a) => ledger.importStatement(onlyPicked(a)),
  ...chat.commands,
  ...assistant.commands,
  ...Object.fromEntries(
    Object.entries(assistant.changes).map(([name, change]) => [
      name,
      (a: any) => (settings = { ...settings, ...change(settings, a) }),
    ]),
  ),
};

const CHANGES: Record<string, Area[]> = {
  start_empty: ["finance"],
  reset_settings: ["settings"],
  close_old_data_notice: ["settings"],
  set_look: ["settings"],
  make_backup: ["settings"],
  finance_action: ["finance"],
  import_statement: ["finance"],
  ...Object.fromEntries(Object.keys(assistant.changes).map((name) => [name, ["settings"]])),
  ...Object.fromEntries(
    ["send_message", "retry_turn", "update_chat", "delete_chat", "restore_chat"].map((name) => [name, ["chats"]]),
  ),
  ...Object.fromEntries(
    ["save_library", "rename_library", "delete_library", "restore_library"].map((name) => [name, ["library"]]),
  ),
};

// Mock of @tauri-apps/api/core. An unknown command throws, so that a missing one is
// noticed in tests.
export async function invoke<T>(cmd: string, args: object = {}): Promise<T> {
  const handler = commands[cmd];
  if (!handler) throw new Error(`mock invoke: no handler for "${cmd}"`);
  if (/^finance_|_statement$/.test(cmd) && start().state !== "ok") throw "Your data isn't open yet.";
  const answer = structuredClone(await handler(args)) as T;
  if (CHANGES[cmd]) emit("data_changed", { areas: CHANGES[cmd] });
  return answer;
}
