import { ipc, type Provider } from "$lib/ipc";

/** What the window knows about the assistant, from the settings and the Library. */
export const assistant = $state({
  on: false,
  provider: null as Provider | null,
  model: null as string | null,
  /** Online providers that have a key. */
  keys: [] as Provider[],
  hideAmounts: true,
  /** How many things are in the library. */
  saved: 0,
});

async function settings() {
  const s = await ipc.getSettings();
  Object.assign(assistant, {
    on: s.assistant.on,
    provider: s.assistant.provider,
    model: s.assistant.model,
    keys: (Object.keys(s.providers) as Provider[]).filter((p) => s.providers[p].keySaved),
    hideAmounts: s.hideAmounts,
  });
}
async function library() {
  assistant.saved = (await ipc.listLibrary({ offset: 0, limit: 1 })).total;
}
// Until they can be read, the assistant stays off and amounts hidden.
const read = (load: () => Promise<unknown>) => void load().catch((e) => console.error(e));
read(settings);
read(library);
void ipc.onDataChanged((areas) => {
  if (areas.includes("settings")) read(settings);
  if (areas.includes("library")) read(library);
});

const NAMES: Record<Provider, string> = { ollama: "Ollama", anthropic: "Anthropic", openai: "OpenAI", gemini: "Google" };
export const providerName = (p: Provider | null) => (p ? NAMES[p] : "the model provider");
/** Where the answers come from. */
export const where = (p: Provider | null) => (!p ? "" : p === "ollama" ? "On this Mac" : `Online: ${NAMES[p]}`);
