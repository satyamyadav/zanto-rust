import { financeAction, financeQuery, importStatement, readStatement } from "./finance";

// One answer for each command in `generate_handler!`.
const backend: Record<string, (args: any) => Promise<unknown>> = {
  finance_query: (a) => financeQuery(a.name, a.args),
  finance_action: (a) => financeAction(a.name, a.args),
  finance_read_statement: readStatement,
  finance_import_statement: importStatement,
  // Tests choose the files with `window.__mockFiles`.
  pick_files: async () => (globalThis as any).__mockFiles ?? [],
};

// Mock of @tauri-apps/api/core. An unknown command throws, so that a missing one is
// noticed in tests.
export async function invoke<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  const handler = backend[cmd];
  if (!handler) throw new Error(`mock invoke: no handler for "${cmd}"`);
  return (await handler(args)) as T;
}
