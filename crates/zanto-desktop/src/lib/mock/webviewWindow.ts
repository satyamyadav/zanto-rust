type DragPayload = { type: "enter" | "over" | "leave" | "drop"; paths: string[] };
type DropHandler = (e: { payload: DragPayload }) => void;
// Like Tauri: every listener hears it, and one that stops takes only itself away.
const handlers = new Set<DropHandler>();

export function getCurrentWebviewWindow() {
  return {
    onDragDropEvent(cb: DropHandler) {
      handlers.add(cb);
      return Promise.resolve(() => void handlers.delete(cb));
    },
  };
}

// Test-facing: simulate a native file drop.
export function emitDrop(payload: DragPayload): void {
  handlers.forEach((handle) => handle({ payload }));
}
