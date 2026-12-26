<script lang="ts">
  import { onMount } from "svelte";
  import { ipc, APP_CHANGED } from "$lib/ipc";
  import { Button } from "$lib/components/ui/button";

  type Change = { id: number; label: string; by: "user" | "ai"; time: string };

  // `onOutside`: the data changed, but not through the open tab.
  let { onOutside }: { onOutside: () => void } = $props();

  let changes = $state<Change[]>([]);
  let open = $state(false);
  let busy = $state(false);
  let error = $state<string | null>(null);

  async function load() {
    try {
      changes = (await ipc.queryApp("finance", "changes")).changes;
    } catch (e) {
      error = `${e}`;
    }
  }

  onMount(() => {
    const changed = () => {
      error = null;
      void load();
    };
    void load();
    window.addEventListener(APP_CHANGED, changed);
    // The AI may have changed something during its turn.
    const un = ipc.onChatDone(async () => {
      const before = changes[0]?.id;
      await load();
      if (changes[0]?.id !== before) onOutside();
    });
    return () => {
      window.removeEventListener(APP_CHANGED, changed);
      void un.then((f) => f());
    };
  });

  async function undo(id: number) {
    busy = true;
    try {
      await ipc.runAppAction("finance", "undo", { id });
      onOutside();
    } catch (e) {
      error = `${e}`;
    } finally {
      busy = false;
    }
  }
</script>

{#snippet change(c: Change)}
  <span class="min-w-0 flex-1 break-words">{c.label}{#if c.by === "ai"}<span class="text-muted-foreground"> · by the AI</span>{/if}</span>
  <Button size="sm" variant="ghost" disabled={busy} aria-label={`Undo: ${c.label}`} onclick={() => undo(c.id)}>Undo</Button>
{/snippet}

{#if changes.length || error}
  <section aria-label="Recent changes" class="rounded-md border border-border bg-muted/40 px-3 py-1 text-xs">
    {#if error}<div role="alert" class="py-1 text-destructive">{error}</div>{/if}
    {#if changes.length}
      <div class="flex items-center gap-2">
        {@render change(changes[0])}
        {#if changes.length > 1}
          <Button size="sm" variant="ghost" aria-expanded={open} onclick={() => (open = !open)}>{open ? "Hide" : "Earlier"}</Button>
        {/if}
      </div>
      {#if open}
        <ul class="max-h-60 overflow-y-auto border-t border-border">
          {#each changes.slice(1) as c (c.id)}
            <li class="flex items-center gap-2" title={c.time}>{@render change(c)}</li>
          {/each}
        </ul>
      {/if}
    {/if}
  </section>
{/if}
