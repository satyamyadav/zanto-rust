// Links in text from the model. Only our own code opens them, and the address is shown first.
import { ipc } from "$lib/ipc";
import { confirm } from "$lib/stores/confirm.svelte";
import { say } from "$lib/stores/toast.svelte";

export async function openLink(url: URL) {
  const yes = await confirm({ title: "Open this page in your browser?", body: url.href, action: "Open page" });
  if (yes) await ipc.openUrl(url.href).catch((e) => say(String(e)));
}
export const openFile = (path: string) => ipc.openPath(path).catch((e) => say(String(e)));
export async function copy(text: string, what = "Copied") {
  try {
    await navigator.clipboard.writeText(text);
    say(what);
  } catch {
    say("Copying didn't work.");
  }
}
