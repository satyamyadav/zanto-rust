// Mock of @tauri-apps/api/event.
export type UnlistenFn = () => void;
type Handler = (event: { payload: any }) => void;
const handlers = new Map<string, Set<Handler>>();

export async function listen<T>(event: string, cb: (event: { payload: T }) => void): Promise<UnlistenFn> {
  const set = handlers.get(event) ?? new Set();
  handlers.set(event, set.add(cb));
  return () => void set.delete(cb);
}

/** What Rust does; tests may call it too. */
export function emit(event: string, payload: unknown): void {
  handlers.get(event)?.forEach((h) => h({ payload }));
}
