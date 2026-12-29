<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import { ipc, type ChatError } from "$lib/ipc";
  import { assistant, providerName, receiver } from "$lib/stores/assistant.svelte";
  import type { Chat } from "$lib/stores/chat.svelte";
  import { nav } from "$lib/stores/nav.svelte";
  import { say } from "$lib/stores/toast.svelte";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";

  /** `last`: only the last answer can be tried again. */
  let { error, chat, last, onmodel }: { error: ChatError; chat: Chat; last: boolean; onmodel: () => void } = $props();

  const who = $derived(providerName(error.provider));
  const model = $derived(chat.info?.model ?? assistant.model ?? "");
  const TEXT = $derived({
    not_running: error.provider === "server" ? `zanto can't reach ${who}.` : "Ollama isn't running on this Mac.",
    no_model: `The model ${model} isn't installed any more.`,
    bad_key: `${who} didn't accept your key.`,
    no_credit: `Your ${who} account has no credit left.`,
    busy: `${who} is busy right now.`,
    offline: "No internet connection.",
    too_long: "This chat is too long for the model.",
    refused: "The model refused to answer.",
    timeout: `No answer for ${error.provider === "ollama" || error.provider === "server" ? 5 : 2} minutes.`,
    empty: "The model gave no answer.",
    needs_consent: `This chat holds finance data. To go on, it would be sent to ${receiver(error.provider)}.`,
    other: "Something went wrong with the model.",
  });
  const ACCOUNT = {
    openai: "https://platform.openai.com/settings/organization/billing",
    anthropic: "https://console.anthropic.com/settings/billing",
    gemini: "https://aistudio.google.com/usage",
    ollama: "https://ollama.com",
    // A server of the user's own has no account page.
    server: null,
  };
  const open = (url: string) => ipc.openUrl(url).catch((e) => say(String(e)));
  /** The Ollama app wasn't there to open. */
  let website = $state(false);
  async function openOllama() {
    try {
      website = !(await ipc.openOllama());
    } catch (e) {
      say(String(e));
    }
  }
  const AGAIN = ["not_running", "busy", "offline", "too_long", "timeout", "empty", "other"];
  async function allow() {
    try {
      await ipc.setProviderOptions(error.provider!, { financeConsent: true });
      await chat.retry();
    } catch (e) {
      say(String(e));
    }
  }
  async function local() {
    try {
      const { models } = await ipc.listModels("ollama");
      if (!models.length) return say("There is no model on this Mac yet.");
      const name = assistant.provider === "ollama" && assistant.model ? assistant.model : models[0].name;
      chat.info = await ipc.updateChat(chat.id, { provider: "ollama", model: name });
      await chat.retry();
    } catch (e) {
      say(String(e));
    }
  }
</script>

<div role="alert" class="rounded-lg bg-destructive-soft px-4 py-3 text-destructive-soft-foreground">
  <p class="flex items-start gap-2"><TriangleAlert class="mt-0.5 size-4 shrink-0" />{TEXT[error.code]}</p>
  <div class="mt-2 flex flex-wrap gap-2 text-foreground empty:hidden">
    {#if error.code === "not_running" && error.provider !== "server"}<Button variant="outline" size="sm" onclick={openOllama}>Open Ollama</Button>{/if}
    {#if error.code === "bad_key"}<Button variant="outline" size="sm" onclick={() => nav.go({ kind: "settings", section: "assistant" })}>Change key</Button>{/if}
    {#if error.code === "no_credit" && error.provider && ACCOUNT[error.provider]}<Button variant="outline" size="sm" onclick={() => open(ACCOUNT[error.provider!]!)}>Open account page</Button>{/if}
    {#if error.code === "too_long"}<Button variant="outline" size="sm" onclick={() => nav.go({ kind: "chat", chatId: null })}>New chat</Button>{/if}
    {#if last && assistant.on && !chat.running}
      {#if error.code === "needs_consent"}
        <Button size="sm" onclick={allow}>Allow for {receiver(error.provider)}</Button>
        <Button variant="outline" size="sm" onclick={local}>Use the model on this Mac</Button>
        <Button variant="outline" size="sm" onclick={() => nav.go({ kind: "chat", chatId: null })}>New chat</Button>
      {/if}
      {#if AGAIN.includes(error.code)}<Button variant="outline" size="sm" onclick={() => chat.retry()}>Try again</Button>{/if}
    {/if}
    {#if error.code === "no_model" || error.code === "empty"}<Button variant="outline" size="sm" onclick={onmodel}>Choose a model</Button>{/if}
  </div>
  {#if website}<p role="status" class="mt-2">zanto couldn't open an Ollama app on this Mac, so it opened ollama.com.</p>{/if}
  {#if error.detail}
    <details class="mt-2 text-xs">
      <summary class="cursor-pointer">Details</summary>
      <p class="mt-1 break-words">{error.detail}</p>
    </details>
  {/if}
</div>
