<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import { day } from "$lib/format";
  import { ipc, type StartState } from "$lib/ipc";
  import { confirm } from "$lib/stores/confirm.svelte";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import { restore } from "./restore";
  import UpdateCheck from "./UpdateCheck.svelte";

  /** The data can't be opened. `onretry` starts again. */
  let { start, onretry }: { start: StartState; onretry: () => unknown } = $props();

  const TITLES = {
    ok: "",
    damaged: "Something is wrong with your data",
    newer: "Please update zanto",
    locked: "Your data can't be opened right now",
    no_space: "Your disk is full",
  };
  const newest = $derived(start.backups.at(0));

  let busy = $state(false);
  let error = $state<string | null>(null);
  let leaving = $state(false);
  async function run(act: () => unknown) {
    busy = true;
    error = null;
    try {
      await act();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function retry() {
    const before = start.state;
    await onretry();
    if (start.state === before) error = "It still doesn't work.";
  }

  async function startEmpty() {
    const yes = await confirm({
      title: "Start without your data?",
      body: "zanto begins as new. The damaged file stays on this Mac under another name.",
      action: "Start empty",
    });
    if (!yes) return;
    await ipc.startEmpty();
    await onretry();
  }
</script>

<div class="space-y-6">
  <div role="alert" class="space-y-3 text-center">
    <TriangleAlert class="mx-auto size-8 text-warning-soft-foreground" />
    <h1 class="text-[1.375rem] leading-tight font-semibold">{TITLES[start.state]}</h1>
    <p>{start.message ?? "zanto can't open your data."}</p>
  </div>

  {#if leaving}
    <p role="status" class="text-center">Your backup is being restored. zanto starts again in a moment.</p>
  {:else if start.state === "damaged"}
    <div class="space-y-3 rounded-xl border bg-card p-4">
      <p>
        If you have a backup, restore it. Nothing is deleted: the damaged file is kept.
        {#if newest}
          zanto also made a copy itself, the last one on {day(newest.date)}. You find it in the folder that opens.
        {/if}
      </p>
      <Button class="w-full" disabled={busy} onclick={() => run(async () => (leaving = await restore()))}>Restore a backup…</Button>
    </div>
    <div class="flex flex-wrap justify-center gap-2">
      <Button variant="ghost" disabled={busy} onclick={() => run(retry)}>Try again</Button>
      <Button variant="ghost" onclick={() => run(() => ipc.showInFinder(start.path))}>Show the file</Button>
      <Button variant="ghost" disabled={busy} onclick={() => run(startEmpty)}>Start empty…</Button>
    </div>
  {:else if start.state === "newer"}
    <div class="@container rounded-xl border bg-card"><UpdateCheck title="Your data is safe" /></div>
  {:else}
    <div class="flex justify-center"><Button disabled={busy} onclick={() => run(retry)}>Try again</Button></div>
  {/if}
  {#if error}<p role="alert" class="text-center text-destructive-soft-foreground">{error}</p>{/if}
</div>
