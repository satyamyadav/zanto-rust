<script lang="ts">
  import Loaded from "$lib/components/Loaded.svelte";
  import { Button } from "$lib/components/ui/button";
  import { ipc } from "$lib/ipc";
  import { live } from "$lib/stores/live.svelte";
  import Group from "./Group.svelte";
  import Row from "./Row.svelte";
  import UpdateCheck from "./UpdateCheck.svelte";

  const about = live(ipc.about);

  const LINKS = [
    {
      title: "Website",
      hint: "What zanto does, and help.",
      action: "Open website",
      url: "https://satyamyadav.github.io/zanto-rust/",
    },
    {
      title: "Licences",
      hint: "zanto is free and open: MIT licence. It is built with the work of others, among them SQLite, Tauri, Svelte, Lucide, Inter and Space Grotesk.",
      action: "Read the licence",
      url: "https://github.com/satyamyadav/zanto-rust/blob/main/LICENSE",
    },
  ];
</script>

<Loaded from={about}>
  {#snippet children({ version })}
    <Group>
      <UpdateCheck title="zanto {version}" />
      {#each LINKS as { title, hint, action, url } (url)}
        <Row {title} {hint}>
          {#snippet children(run)}
            <Button variant="outline" onclick={() => run(() => ipc.openUrl(url), null)}>{action}</Button>
          {/snippet}
        </Row>
      {/each}
    </Group>
  {/snippet}
</Loaded>
