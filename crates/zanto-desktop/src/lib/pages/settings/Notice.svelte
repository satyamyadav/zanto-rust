<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import { ipc, type StartState } from "$lib/ipc";
  import { say } from "$lib/stores/toast.svelte";
  import Banner from "./Banner.svelte";

  /** Above every page: what the user must know about the last start. */
  let { start }: { start: StartState } = $props();

  /** The message the user has read. Rust keeps it until zanto ends. */
  let read = $state<string | null>(null);
  const file = $derived(start.oldDataCopy?.split(/[/\\]/).pop());

  function done(act: Promise<unknown>) {
    act.catch((e) => say(String(e)));
    // The button is gone.
    document.querySelector("h1")?.focus({ preventScroll: true });
  }
</script>

{#if start.message && start.message !== read}
  <Banner text={start.message}>
    <Button
      variant="outline"
      onclick={() => {
        read = start.message;
        done(Promise.resolve());
      }}
    >
      OK
    </Button>
  </Banner>
{/if}
{#if start.oldDataCopy}
  <Banner
    text={file?.endsWith(".json")
      ? "zanto was rebuilt. Your old settings could not be taken over. The old file is kept."
      : `zanto was rebuilt and starts fresh. Your old finance data could not be taken over. It is kept in the file “${file}”.`}
  >
    <Button variant="outline" onclick={() => ipc.showInFinder(start.oldDataCopy!).catch((e) => say(String(e)))}>Show</Button>
    <Button variant="outline" onclick={() => done(ipc.closeOldDataNotice())}>OK</Button>
  </Banner>
{/if}
