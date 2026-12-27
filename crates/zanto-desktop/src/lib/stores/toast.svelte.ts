/** `undo` answers false if the user decided against it. If it fails, it throws. */
type Toast = { text: string; undo?: () => Promise<boolean | void> };

let current = $state.raw<Toast | null>(null);
let spoken = $state("");

export const toast = {
  get current() {
    return current;
  },
  get spoken() {
    return spoken;
  },
};

/** For VoiceOver only. The extra space makes it read the same text twice. */
export function announce(text: string) {
  spoken = spoken === text ? `${text}\u00a0` : text;
}

/** A line at the bottom, for 10 seconds. It replaces the one before. */
export function say(text: string, undo?: Toast["undo"]) {
  current = { text, undo };
  announce(text);
}

export function closeToast() {
  current = null;
}

/** The button in the toast, and ⌘Z. */
export async function undoLast() {
  const mine = current;
  if (!mine?.undo) return;
  // Not twice while it runs.
  current = { text: mine.text };
  try {
    if ((await mine.undo()) === false) current = mine;
    else say("Undone");
  } catch (e) {
    say(String(e));
  }
}
