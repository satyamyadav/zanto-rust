<script lang="ts">
  import Loaded from "$lib/components/Loaded.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import { Button } from "$lib/components/ui/button";
  import { ipc } from "$lib/ipc";
  import { live } from "$lib/stores/live.svelte";
  import { nav, type Page } from "$lib/stores/nav.svelte";
  import { say } from "$lib/stores/toast.svelte";
    import Coins from "@lucide/svelte/icons/coins";
  import Database from "@lucide/svelte/icons/database";
  import Info from "@lucide/svelte/icons/info";
  import Palette from "@lucide/svelte/icons/palette";
  import About from "./About.svelte";
  import Banner from "./Banner.svelte";
  import Data from "./Data.svelte";
  import { besides } from "./files";
  import General from "./General.svelte";
  import Money from "./Money.svelte";

  let { page }: { page: Page & { kind: "settings" } } = $props();

  /** `id` is the `section` of the page. */
  const SECTIONS = [
    { id: "general", name: "General", Icon: Palette },
    { id: "money", name: "Money", Icon: Coins },
    { id: "data", name: "Data", Icon: Database },
    { id: "about", name: "About", Icon: Info },
  ];
  const open = $derived((SECTIONS.find((s) => s.id === page.section) ?? SECTIONS[0]).id);

  const start = live(ipc.startState, "settings");

  async function act(what: () => Promise<unknown>) {
    try {
      await what();
    } catch (e) {
      say(String(e));
    }
  }
  const startFresh = () =>
    act(async () => {
      await ipc.resetSettings();
      say("Your settings start fresh. The damaged file is kept.");
      // The button is gone.
      document.querySelector("h1")?.focus();
    });
</script>

<div class="@container">
  <PageHeader title="Settings" />
  <Loaded from={start}>
    {#snippet children(start)}
      {@const readonly = start.settings !== "ok"}
      {#if start.settings === "damaged"}
        <Banner text="Your settings file is damaged, so zanto uses its normal settings and can't save new ones. Your accounts and transactions are safe.">
          <Button variant="outline" onclick={() => act(() => ipc.showInFinder(besides(start.path, "settings.json")))}>Show file</Button>
          <Button onclick={startFresh}>Start fresh</Button>
        </Banner>
      {:else if start.settings === "newer"}
        <Banner text="Your settings were saved by a newer zanto. This version can use them, but not change them. Please update.">
          {#if open !== "about"}
            <Button variant="outline" onclick={() => nav.replace({ kind: "settings", section: "about" })}>Go to updates</Button>
          {/if}
        </Banner>
      {/if}
      <div class="grid gap-6 @3xl:grid-cols-[180px_minmax(0,1fr)] @3xl:gap-8">
        <nav aria-label="Settings" class="flex flex-wrap gap-0.5 self-start @3xl:flex-col">
          {#each SECTIONS as { id, name, Icon } (id)}
            <button
              type="button"
              aria-current={open === id ? "true" : undefined}
              class={[
                "flex h-9 items-center gap-2 rounded-md px-3 outline-none focus-visible:ring-2 focus-visible:ring-ring",
                open === id ? "bg-accent font-medium text-accent-foreground" : "hover:bg-muted",
              ]}
              onclick={() => nav.replace({ kind: "settings", section: id })}
            >
              <Icon class="hidden size-4 shrink-0 @md:block" />{name}
            </button>
          {/each}
        </nav>
        <div class="@container max-w-2xl">
          {#if open === "general"}
            <General {readonly} />
          {:else if open === "money"}
            <Money />
          {:else if open === "data"}
            <Data {readonly} {start} />
          {:else}
            <About />
          {/if}
        </div>
      </div>
    {/snippet}
  </Loaded>
</div>
