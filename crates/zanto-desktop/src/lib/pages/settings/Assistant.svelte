<script lang="ts">
  import Loaded from "$lib/components/Loaded.svelte";
  import { Button } from "$lib/components/ui/button";
  import { ipc } from "$lib/ipc";
  import { live } from "$lib/stores/live.svelte";
  import { nav } from "$lib/stores/nav.svelte";
  import { NAMES, ONLINE, where } from "./assistant";
  import Group from "./Group.svelte";
  import KeyRow from "./KeyRow.svelte";
  import ModelCheck from "./ModelCheck.svelte";
  import Row from "./Row.svelte";
  import Toggle from "./Toggle.svelte";

  let { readonly }: { readonly: boolean } = $props();

  const settings = live(ipc.getSettings, "settings");
  /** Goes up with every "Test". */
  let tests = $state(0);
  const setup = () => nav.go({ kind: "setup" });
</script>

<Loaded from={settings}>
  {#snippet children(s)}
    {@const model = where(s)}
    {@const on = s.assistant.on && !!model}
    <div class="space-y-6">
      <Group>
        <Row title="Assistant" hint={on ? "On." : "Off. It answers questions about your money, and can make changes when you say yes."}>
          {#snippet children(run, label)}
            {#if model}
              <Toggle {label} checked={on} disabled={readonly} onchange={(to) => run(() => ipc.setAssistant(to, s.assistant.provider, s.assistant.model))} />
            {:else}
              <Button disabled={readonly} onclick={setup}>Turn on the assistant</Button>
            {/if}
          {/snippet}
        </Row>
        {#if model}
          <Row title="Where it runs" hint={model}>
            <Button variant="outline" onclick={() => tests++}>Test</Button>
            <Button variant="outline" disabled={readonly} onclick={setup}>Change</Button>
          </Row>
          {#if tests}
            <div class="p-4">
              {#key `${tests} ${model}`}<ModelCheck provider={s.assistant.provider!} model={s.assistant.model!} />{/key}
            </div>
          {/if}
        {/if}
      </Group>

      <Group title="Keys">
        {#each ONLINE as provider (provider)}<KeyRow {provider} settings={s} {readonly} />{/each}
      </Group>

      <Group title="Finance data">
        {#each s.financeConsent as p (p)}
          {@const name = p === "server" ? (s.providers.server.host ?? NAMES[p]) : NAMES[p]}
          <Row title={name} hint="May see your finance data when a question needs it.">
            {#snippet children(run)}
              <Button variant="outline" disabled={readonly} aria-label="Stop sending finance data to {name}" onclick={() => run(() => ipc.setProviderOptions(p, { financeConsent: false }))}>Don't allow any more</Button>
            {/snippet}
          </Row>
        {:else}
          <p class="p-4 text-muted-foreground">No online service may see your finance data. zanto asks before it sends any.</p>
        {/each}
      </Group>

      <Group>
        <Row title="Tell me when an answer is ready" hint="Only when zanto isn't in front. Never with amounts or names.">
          {#snippet children(run, label)}
            <Toggle {label} checked={s.notifications} disabled={readonly} onchange={(notifications) => run(() => ipc.setAdvanced({ notifications }))} />
          {/snippet}
        </Row>
      </Group>
    </div>
  {/snippet}
</Loaded>
