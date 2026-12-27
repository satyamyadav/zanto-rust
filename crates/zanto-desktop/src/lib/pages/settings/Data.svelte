<script lang="ts">
  import Loaded from "$lib/components/Loaded.svelte";
  import { Button } from "$lib/components/ui/button";
  import { day } from "$lib/format";
  import { ipc, type Copy, type StartState } from "$lib/ipc";
  import { confirm } from "$lib/stores/confirm.svelte";
  import { live } from "$lib/stores/live.svelte";
  import { announce, say } from "$lib/stores/toast.svelte";
  import { besides, time } from "./files";
  import Group from "./Group.svelte";
  import { restore } from "./restore";
  import Row from "./Row.svelte";
  import Toggle from "./Toggle.svelte";

  let { readonly, start }: { readonly: boolean; start: StartState } = $props();

  const settings = live(ipc.getSettings, "settings");
  const copies = live(ipc.listCopies);

  /** The file of the last backup, while this page is open. */
  let made = $state<string | null>(null);
  let busy = $state<"backup" | "restore" | "delete" | null>(null);
  /** zanto starts again: nothing here can be used any more. */
  let leaving = $state<string | null>(null);

  /** One at a time: a file dialog may be open. */
  async function only(what: typeof busy, act: () => Promise<unknown>) {
    busy = what;
    try {
      await act();
    } finally {
      busy = null;
    }
  }

  const backUp = () =>
    only("backup", async () => {
      const file = await ipc.makeBackup();
      if (!file) return;
      made = file.path;
      announce("Your backup is saved");
    });
  const chooseBackup = () =>
    only("restore", async () => {
      if (await restore()) leaving = "Your backup is being restored. zanto starts again in a moment.";
    });

  const KINDS: [start: string, text: string][] = [
    ["before-update-", "Before an update"],
    ["before-restore-", "Before a restore"],
    ["before-delete-", "Before everything was deleted"],
    ["zanto-before-finance-v2", "Finance data of an older zanto"],
    ["zanto-damaged-", "Damaged data"],
  ];
  const kind = (copy: Copy) => KINDS.find(([start]) => copy.name.startsWith(start))?.[1] ?? copy.name;
  /** As in the Finder. */
  function size(bytes: number): string {
    const [unit, by] = bytes >= 1e9 ? ["gigabyte", 1e9] : bytes >= 1e6 ? ["megabyte", 1e6] : ["kilobyte", 1e3];
    const digits = unit === "kilobyte" ? 0 : 1;
    return new Intl.NumberFormat(undefined, { style: "unit", unit, maximumFractionDigits: digits }).format(Math.max(bytes / by, 1));
  }
  async function deleteCopy(copy: Copy) {
    const yes = await confirm({
      title: "Delete this copy?",
      body: `${kind(copy)}, ${time(copy.date)}. It can't be brought back. Your present data stays.`,
      action: "Delete the copy",
      destructive: true,
    });
    if (!yes) return;
    await ipc.deleteCopy(copy.name);
    say("The copy is deleted");
    await copies.reload();
    // Its button is gone.
    document.getElementById("copies")?.focus();
  }

  let keep = $state(true);
  const deleteEverything = () =>
    only("delete", async () => {
      const yes = await confirm({
        title: "Delete everything?",
        body:
          "All accounts, transactions, budgets and settings are removed from this Mac, and zanto starts as new. " +
          (keep
            ? "The copies zanto made stay on this Mac, with a new one of today. You find them here later, under “Copies made by zanto”."
            : "All copies zanto made are deleted too. Only backups you saved yourself can bring your data back."),
        action: "Delete everything",
        destructive: true,
        word: "delete",
      });
      if (!yes) return;
      await ipc.deleteEverything("delete", keep);
      localStorage.clear();
      leaving = "Everything is being deleted. zanto starts again in a moment.";
    });
</script>

{#if leaving}
  <p role="status" class="rounded-xl border bg-card px-6 py-16 text-center">{leaving}</p>
{:else}
  <div class="space-y-8">
    <Loaded from={settings}>
      {#snippet children(settings)}
        <Group title="Backup">
          <Row
            title={settings.lastBackup ? `Last backup: ${day(settings.lastBackup)}` : "No backup yet"}
            hint="Saves everything in one file. Keep it on another disk. The file isn't encrypted: whoever has it can read it."
          >
            {#snippet children(run)}
              <Button disabled={!!busy} onclick={() => run(backUp, null)}>
                {busy === "backup" ? "Backing up…" : "Back up…"}
              </Button>
            {/snippet}
          </Row>
          {#if made}
            <Row title="Your backup is saved" hint={made}>
              {#snippet children(run)}
                <Button variant="outline" onclick={() => run(() => ipc.showInFinder(made!), null)}>Show in Finder</Button>
              {/snippet}
            </Row>
          {/if}
          <Row title="Remind me" hint="A line on the Overview after 30 days without a backup.">
            {#snippet children(run, label)}
              <Toggle
                {label}
                checked={settings.remindBackup}
                disabled={readonly}
                onchange={(remindBackup) => run(() => ipc.setLook({ remindBackup }))}
              />
            {/snippet}
          </Row>
          <Row title="Restore a backup" hint="Replaces what is in zanto now. You see what is in the backup first.">
            {#snippet children(run)}
              <Button variant="outline" disabled={!!busy} onclick={() => run(chooseBackup, null)}>
                Restore…
              </Button>
            {/snippet}
          </Row>
        </Group>
      {/snippet}
    </Loaded>

    <Group title="On this Mac">
      <Row title="Your data" hint={start.path}>
        {#snippet children(run)}
          <Button variant="outline" onclick={() => run(() => ipc.showInFinder(start.path), null)}>Show in Finder</Button>
        {/snippet}
      </Row>
    </Group>

    <section class="space-y-2">
      <h2 id="copies" tabindex="-1" class="text-base font-semibold outline-none">Copies made by zanto</h2>
      <Loaded from={copies}>
        {#snippet children(copies)}
          <ul class="divide-y rounded-xl border bg-card">
            {#each copies as copy (copy.name)}
              {@const name = `${kind(copy)}, ${time(copy.date)}`}
              <li>
                <Row title={kind(copy)} hint="{time(copy.date)} · {size(copy.bytes)}">
                  {#snippet children(run)}
                    <Button
                      variant="outline"
                      size="sm"
                      aria-label="Show in Finder: {name}"
                      onclick={() => run(() => ipc.showInFinder(besides(start.path, copy.name)), null)}
                    >
                      Show
                    </Button>
                    <Button variant="outline" size="sm" aria-label="Delete: {name}" onclick={() => run(() => deleteCopy(copy), null)}>
                      Delete
                    </Button>
                  {/snippet}
                </Row>
              </li>
            {:else}
              <li class="p-4 text-muted-foreground">None yet. zanto makes one by itself before an update and before a restore.</li>
            {/each}
          </ul>
        {/snippet}
      </Loaded>
    </section>

    <Group title="Delete everything">
      <Row title="Keep a safety copy on this Mac" hint={keep ? "The older copies zanto made stay too." : "All copies zanto made are deleted too."}>
        {#snippet children(_, label)}<Toggle {label} checked={keep} onchange={(on) => (keep = on)} />{/snippet}
      </Row>
      <Row title="Start as new" hint="Removes all accounts, transactions, budgets and settings from this Mac.">
        {#snippet children(run)}
          <Button variant="destructive" disabled={!!busy} onclick={() => run(deleteEverything, null)}>Delete everything…</Button>
        {/snippet}
      </Row>
    </Group>
    <p class="text-xs text-muted-foreground">
      Documents saved with an older zanto are in the folder “artifacts” next to your data. They aren't part of a backup, and
      “Delete everything” leaves them there.
    </p>
  </div>
{/if}
