/** Words for the assistant, shared by its setup and its settings. */
import type { ChatError, Provider, Settings } from "$lib/ipc";

export type Online = Exclude<Provider, "ollama" | "server">;
export const ONLINE: Online[] = ["openai", "anthropic", "gemini"];
export const NAMES: Record<Provider, string> = { ollama: "Ollama", openai: "OpenAI", anthropic: "Anthropic", gemini: "Google", server: "Your server" };
export const KEY_PAGES: Record<Online, string> = {
  openai: "https://platform.openai.com/api-keys",
  anthropic: "https://console.anthropic.com/settings/keys",
  gemini: "https://aistudio.google.com/apikey",
};
const ACCOUNT_PAGES: Record<Online, string> = {
  openai: "https://platform.openai.com/settings/organization/billing",
  anthropic: "https://console.anthropic.com/settings/billing",
  gemini: "https://aistudio.google.com",
};
export const accountPage = (p: Provider) => (p === "ollama" || p === "server" ? null : ACCOUNT_PAGES[p]);

/** Checked before each release (spec 04, step 2b). The first model of the list that fits is marked. */
const RECOMMENDED: Record<Online, RegExp> = {
  openai: /^gpt-5[.\d]*(-mini)?$/,
  anthropic: /^claude-sonnet/,
  gemini: /^gemini-[.\d]+-flash$/,
};
export const recommended = (p: Online, names: string[]) => names.find((n) => RECOMMENDED[p].test(n));

/** The model that is suggested on this Mac (spec 02 section 3.5). */
export const LOCAL = { name: "qwen3.5:9b", size: "6.6 GB" };

/** Spec 02 section 4.5. */
export function problemText({ code, provider }: ChatError, model = ""): string {
  const who = NAMES[provider ?? "ollama"];
  const own = provider === "server";
  return {
    not_running: own ? "zanto can't reach your server. Is it running?" : "Ollama isn't running on this Mac.",
    no_model: `The model ${model} isn't installed any more.`,
    bad_key: `${who} didn't accept ${own ? "the" : "your"} key.`,
    no_credit: `Your ${who} account has no credit left.`,
    busy: `${who} is busy right now.`,
    offline: own ? "The connection to your server was lost." : "No internet connection.",
    too_long: "This chat is too long for the model.",
    refused: "The model refused to answer.",
    timeout: `No answer for ${own || provider === "ollama" ? 5 : 2} minutes.`,
    empty: "The model gave no answer.",
    needs_consent: `${who} may not see finance data.`,
    other: "Something went wrong with the model.",
  }[code];
}

function place(s: Settings, p: Provider) {
  const { online, host } = s.providers[p];
  if (!online) return "On this Mac";
  return `Online: ${p === "server" ? host : NAMES[p]}`;
}
export const where = (s: Settings) =>
  s.assistant.provider && s.assistant.model ? `${place(s, s.assistant.provider)} · ${s.assistant.model}` : null;
