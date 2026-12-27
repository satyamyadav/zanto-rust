import { invoke } from "@tauri-apps/api/core";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";

/** Fired on `window` after each action that may have changed the data. */
export const APP_CHANGED = "app-changed";
function changed<T>(result: T): T {
  window.dispatchEvent(new Event(APP_CHANGED));
  return result;
}

// Everything the window asks of Rust. Nothing else imports `@tauri-apps`.
export const ipc = {
  financeQuery: (name: string, args: object = {}) => invoke<any>("finance_query", { name, args }),
  financeAction: (name: string, args: object = {}) => invoke<any>("finance_action", { name, args }).then(changed),
  // `choices` are the user's answers for this file; the password is never stored.
  financeReadStatement: (path: string, accountId: number, choices: object, password: string | null) =>
    invoke<any>("finance_read_statement", { path, accountId, choices, password }),
  financeImportStatement: (path: string, accountId: number, choices: object, password: string | null) =>
    invoke<any>("finance_import_statement", { path, accountId, choices, password }).then(changed),
  // Rust reads only files that were chosen here or dropped on the window.
  pickFiles: () => invoke<string[]>("pick_files"),
  onFileDrop: (onDrop: (paths: string[]) => void): Promise<UnlistenFn> =>
    getCurrentWebviewWindow().onDragDropEvent((e) => {
      if (e.payload.type === "drop") onDrop(e.payload.paths);
    }),
};
