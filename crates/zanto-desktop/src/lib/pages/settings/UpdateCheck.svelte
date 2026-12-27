<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import { ipc } from "$lib/ipc";
  import Row from "./Row.svelte";

  let { title }: { title: string } = $props();

  let newer = $state.raw<{ version: string; url: string } | null>();
  let asking = $state(false);
  const hint = $derived(
    newer
      ? `Version ${newer.version} is available.`
      : newer === null
        ? "This is the newest version."
        : "Asks GitHub, where zanto is published. Nothing about you or your data is sent.",
  );

  async function check() {
    asking = true;
    newer = undefined;
    try {
      newer = (await ipc.checkUpdate()).newer;
    } finally {
      asking = false;
    }
  }
</script>

<div role="status">
  <Row {title} {hint}>
    {#snippet children(run)}
      {#if newer}
        <Button onclick={() => run(() => ipc.openUrl(newer!.url), null)}>Open download page</Button>
      {:else}
        <Button variant="outline" disabled={asking} onclick={() => run(check, null)}>
          {asking ? "Checking…" : "Check for updates"}
        </Button>
      {/if}
    {/snippet}
  </Row>
</div>
