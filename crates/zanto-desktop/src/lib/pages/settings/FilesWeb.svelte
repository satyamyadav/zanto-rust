<script lang="ts">
  import Loaded from "$lib/components/Loaded.svelte";
  import { Button } from "$lib/components/ui/button";
  import { ipc } from "$lib/ipc";
  import { live } from "$lib/stores/live.svelte";
  import Group from "./Group.svelte";
  import Row from "./Row.svelte";

  let { readonly }: { readonly: boolean } = $props();

  const settings = live(ipc.getSettings, "settings");
</script>

<Loaded from={settings}>
  {#snippet children(s)}
    <div class="space-y-6">
      {#if !s.folders.length && !s.sites.length}
        <p>The assistant can only see files you attach.</p>
      {/if}
      <Group title="Folders the assistant may read">
        {#each s.folders as folder (folder)}
          <Row title={folder.split("/").pop() || folder} hint={folder}>
            {#snippet children(run)}
              <Button variant="outline" disabled={readonly} aria-label="Remove {folder}" onclick={() => run(() => ipc.setFolders(s.folders.filter((f) => f !== folder), s.sites))}>Remove</Button>
            {/snippet}
          </Row>
        {/each}
        <Row title="Add a folder" hint="It reads these without asking. It asks before every change.">
          {#snippet children(run)}
            <Button variant="outline" disabled={readonly} onclick={() => run(() => ipc.pickFolder("read"), null)}>Add folder</Button>
          {/snippet}
        </Row>
      </Group>
      {#if s.sites.length}
        <Group title="Websites it may open">
          {#each s.sites as site (site)}
            <Row title={site}>
              {#snippet children(run)}
                <Button variant="outline" disabled={readonly} aria-label="Remove {site}" onclick={() => run(() => ipc.setFolders(s.folders, s.sites.filter((x) => x !== site)))}>Remove</Button>
              {/snippet}
            </Row>
          {/each}
        </Group>
      {/if}
    </div>
  {/snippet}
</Loaded>
