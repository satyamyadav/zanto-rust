<script lang="ts">
  import Loaded from "$lib/components/Loaded.svelte";
  import { ipc } from "$lib/ipc";
  import { live } from "$lib/stores/live.svelte";
  import { savedLook } from "$lib/stores/theme.svelte";
  import Group from "./Group.svelte";
  import Pick from "./Pick.svelte";
  import Row from "./Row.svelte";

  let { readonly }: { readonly: boolean } = $props();

  const look = live(savedLook, "settings");
</script>

<Loaded from={look}>
  {#snippet children(look)}
    <Group>
      <Row title="Appearance">
        {#snippet children(run, label)}
          <Pick
            {label}
            value={look.theme}
            options={[["system", "Same as system"], ["light", "Light"], ["dark", "Dark"]]}
            disabled={readonly}
            onpick={(theme) => run(() => ipc.setLook({ theme }))}
          />
        {/snippet}
      </Row>
      <Row title="Size" hint="How large text is, and how much fits on a page.">
        {#snippet children(run, label)}
          <Pick
            {label}
            value={look.density}
            options={[["compact", "Compact"], ["normal", "Normal"], ["relaxed", "Large"]]}
            disabled={readonly}
            onpick={(density) => run(() => ipc.setLook({ density }))}
          />
        {/snippet}
      </Row>
    </Group>
  {/snippet}
</Loaded>
