import { ipc, type Provider } from "$lib/ipc";

/** What the window knows about the assistant, from the settings and the Library. */
export const assistant = $state({
  on: false,
  provider: null as Provider | null,
  model: null as string | null,
  /** Online providers that have a key, and the user's own server once it has an address. */
  keys: [] as Provider[],
  server: { online: true, host: null as string | null },
  ollama: { online: false, host: null as string | null },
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
    keys: (Object.keys(s.providers) as Provider[]).filter((p) => (p === "server" ? !!s.providers[p].address : s.providers[p].keySaved)),
    server: { online: s.providers.server.online, host: s.providers.server.host },
    ollama: { online: s.providers.ollama.online, host: s.providers.ollama.host },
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

const NAMES: Record<Provider, string> = { ollama: "Ollama", anthropic: "Anthropic", openai: "OpenAI", gemini: "Google", server: "your server" };
export const providerName = (p: Provider | null) => (!p ? "the model provider" : p === "server" ? (assistant.server.host ?? NAMES[p]) : NAMES[p]);
/** Who gets finance data after a yes, as `consent_question` in Rust names it. */
export const receiver = (p: Provider | null) =>
  p === "server" && !assistant.server.online ? "Ollama's online service"
  : p === "ollama" && assistant.ollama.online ? `Ollama on ${assistant.ollama.host}`
  : providerName(p);
/** Where the answers come from. */
const here = (p: Provider) => p === "ollama" || (p === "server" && !assistant.server.online);
export const where = (p: Provider | null) => (!p ? "" : here(p) ? "On this Mac" : `Online: ${providerName(p)}`);
