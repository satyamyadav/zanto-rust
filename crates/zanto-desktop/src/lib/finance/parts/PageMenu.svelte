<script lang="ts">
  import Loaded from "$lib/components/Loaded.svelte";
  import Sheet from "$lib/components/Sheet.svelte";
  import { Button } from "$lib/components/ui/button";
  import { day } from "$lib/format";
  import { ipc } from "$lib/ipc";
  import { live } from "$lib/stores/live.svelte";
  import { say } from "$lib/stores/toast.svelte";
  import { undo } from "./act";
  import More, { type MoreItem } from "./More.svelte";
  import { steady } from "./steady";
  import { some } from "./words";

  /** The "…" of a finance page: its own items, then "Recent changes". */
  let { items = [] }: { items?: MoreItem[] } = $props();

  let open = $state(false);
  let busy = $state(false);
  const data = live(async () => (open ? (await ipc.financeQuery("changes")).changes : []), "finance");

  async function takeBack(id: number) {
    busy = true;
    try {
      if (await undo([id])) say("Undone");
    } catch (e) {
      say(String(e));
    } finally {
      busy = false;
    }
  }
</script>

<More items={[...items, { label: "Recent changes", onselect: () => (open = true) }]} />

<Sheet bind:open title="Recent changes">
  <Loaded from={data}>
    {#snippet children(changes)}
      {#if changes.length}
        <ul use:steady class="-my-3 divide-y">
          {#each changes as c (c.id)}
            <li class="flex items-center gap-3 py-3">
              <div class="min-w-0 flex-1">
                <div class="break-words">{c.label}</div>
                <div class="text-xs text-muted-foreground">
                  {day(c.time)}, {c.time.slice(11, 16)}{c.count ? ` · ${some(c.count, "payment")}` : ""}
                </div>
              </div>
              <Button variant="outline" size="sm" disabled={busy} aria-label="Undo: {c.label}" onclick={() => takeBack(c.id)}>Undo</Button>
            </li>
          {/each}
        </ul>
      {:else}
        <p class="text-muted-foreground">Nothing was changed yet. What you change or import is listed here, and you can take it back.</p>
      {/if}
    {/snippet}
  </Loaded>
</Sheet>
