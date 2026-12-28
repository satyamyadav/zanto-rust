<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import * as Menu from "$lib/components/ui/dropdown-menu";
  import { ipc, type Provider } from "$lib/ipc";
  import { assistant, providerName, where } from "$lib/stores/assistant.svelte";
  import type { Chat } from "$lib/stores/chat.svelte";
  import { chats } from "$lib/stores/chats.svelte";
  import { live } from "$lib/stores/live.svelte";
  import { say } from "$lib/stores/toast.svelte";

  /** The model of this chat; without one, of new chats. */
  let { chat, open = $bindable(false) }: { chat: Chat | null; open?: boolean } = $props();

  const provider = $derived(chat?.info?.provider ?? assistant.provider);
  const model = $derived(chat?.info?.model ?? assistant.model);
  let found = $state.raw<{ provider: Provider; name: string }[] | null>(null);

  $effect(() => {
    if (!open) return;
    const providers: Provider[] = ["ollama", ...assistant.keys.filter((k) => k !== "ollama")];
    void Promise.all(
      providers.map((p) => ipc.listModels(p).then((a) => a.models.map((m) => ({ provider: p, name: m.name })), () => [])),
    ).then((lists) => (found = lists.flat()));
  });
  const settings = live(ipc.getSettings, "settings");
  async function choose(provider: Provider, model: string) {
    try {
      // A new chat takes the model used last.
      if (!chat) return void (await ipc.setAssistant(true, provider, model));
      chat.info = await ipc.updateChat(chat.id, { provider, model });
      await chats.reload();
    } catch (e) {
      say(String(e));
    }
  }
</script>

<Menu.Root bind:open>
  <Menu.Trigger>
    {#snippet child({ props })}
      <Button {...props} variant="ghost" size="sm" class="min-w-0 shrink gap-1 font-normal text-muted-foreground">
        <span class="truncate">{model ?? "No model"}</span>
        <span class="whitespace-nowrap">· {where(provider)}</span>
      </Button>
    {/snippet}
  </Menu.Trigger>
  <Menu.Content align="end" class="max-h-72 w-auto min-w-52">
    {#if settings.data?.showContext && chat && chat.context !== null}
      <p class="px-2 py-1 text-xs text-muted-foreground">Context {chat.context} % full</p>
    {/if}
    {#each found ?? [] as m (`${m.provider} ${m.name}`)}
      <Menu.Item onSelect={() => choose(m.provider, m.name)}>
        <span class="flex-1">{m.name}{m.name === model && m.provider === provider ? " ✓" : ""}</span>
        <span class="ml-3 text-muted-foreground">{providerName(m.provider)}</span>
      </Menu.Item>
    {:else}
      <p class="px-2 py-1 text-muted-foreground">{found ? "No model found." : "Looking…"}</p>
    {/each}
  </Menu.Content>
</Menu.Root>
