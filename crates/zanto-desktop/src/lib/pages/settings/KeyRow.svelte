<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { ipc, type Settings } from "$lib/ipc";
  import { confirm } from "$lib/stores/confirm.svelte";
  import { NAMES, type Online } from "./assistant";
  import Row from "./Row.svelte";

  let { provider, settings, readonly }: { provider: Online; settings: Settings; readonly: boolean } = $props();

  let typing = $state(false);
  let key = $state("");
  const saved = $derived(settings.providers[provider].keySaved);
  const environment = $derived(settings.envKeys.includes(provider));

  async function remove() {
    const yes = await confirm({ title: `Delete the ${NAMES[provider]} key?`, body: "It is removed from your Mac's keychain.", action: "Delete the key", destructive: true });
    if (yes) await ipc.clearKey(provider);
  }
</script>

<Row title="{NAMES[provider]} key" hint={saved ? "Saved in your Mac's keychain." : environment ? "Comes from the system environment. It can't be changed here." : "No key."}>
  {#snippet children(run)}
    {#if typing}
      <form class="flex gap-2" onsubmit={(e) => { e.preventDefault(); if (key.trim()) run(async () => { await ipc.setKey(provider, key.trim()); key = ""; typing = false; }); }}>
        <Input type="password" bind:value={key} aria-label="{NAMES[provider]} key" autocomplete="off" spellcheck="false" class="w-48 bg-card" />
        <Button type="submit" disabled={!key.trim()}>Save</Button>
        <Button variant="ghost" onclick={() => { key = ""; typing = false; }}>Cancel</Button>
      </form>
    {:else}
      <Button variant="outline" disabled={readonly} aria-label="{saved ? 'Change' : 'Add'} the {NAMES[provider]} key" onclick={() => (typing = true)}>{saved ? "Change" : "Add"}</Button>
      {#if saved}<Button variant="ghost" disabled={readonly} aria-label="Delete the {NAMES[provider]} key" onclick={() => run(remove, null)}>Delete</Button>{/if}
    {/if}
  {/snippet}
</Row>
