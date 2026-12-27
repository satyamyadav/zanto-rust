// Light, dark and density. Rust keeps the choice; `mode-watcher` colours the window.

import { setMode } from "mode-watcher";
import { ipc, type Look } from "$lib/ipc";

/** The window kept these two itself before there was a settings file. */
const THEME = "mode-watcher-mode";
const DENSITY = "zanto-density";
const MOVED = "zanto-look-moved";

function oldLook(): Partial<Look> {
  const [theme, density] = [localStorage.getItem(THEME), localStorage.getItem(DENSITY)];
  return {
    ...((theme === "light" || theme === "dark") && { theme }),
    ...((density === "compact" || density === "relaxed") && { density }),
  };
}

/** The saved look. An old choice of the window is taken over once. */
export async function savedLook(): Promise<Look> {
  if (localStorage.getItem(MOVED)) return ipc.getSettings();
  const old = oldLook();
  // First, so that the change it makes doesn't begin this again.
  localStorage.setItem(MOVED, "1");
  try {
    if (Object.keys(old).length) await ipc.setLook(old);
  } catch {
    // The settings file can't be changed now. The next start tries again.
    localStorage.removeItem(MOVED);
    return { ...(await ipc.getSettings()), ...old };
  }
  localStorage.removeItem(DENSITY);
  return ipc.getSettings();
}

export function show(look: Look) {
  setMode(look.theme);
  // Scales the whole layout (`app.css`).
  document.documentElement.dataset.density = look.density;
}
