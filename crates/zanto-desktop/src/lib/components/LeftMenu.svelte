<script lang="ts" module>
  import type { Page } from "$lib/stores/nav.svelte";
  import ChartPie from "@lucide/svelte/icons/chart-pie";
  import List from "@lucide/svelte/icons/list";
  import Landmark from "@lucide/svelte/icons/landmark";
  import Target from "@lucide/svelte/icons/target";
  import FileDown from "@lucide/svelte/icons/file-down";

  /** ⌘1 to ⌘5, in this order. */
  export const MENU = [
    { kind: "overview", name: "Overview", Icon: ChartPie },
    { kind: "transactions", name: "Transactions", Icon: List },
    { kind: "accounts", name: "Accounts", Icon: Landmark },
    { kind: "budgets", name: "Budgets", Icon: Target },
    { kind: "import", name: "Import", Icon: FileDown },
  ] satisfies { kind: Page["kind"]; name: string; Icon: unknown }[];
</script>

<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import { ipc } from "$lib/ipc";
  import { live } from "$lib/stores/live.svelte";
  import { nav } from "$lib/stores/nav.svelte";
  import PanelLeft from "@lucide/svelte/icons/panel-left";
  import Settings from "@lucide/svelte/icons/settings";

  let { folded, attention, onfold }: {
    folded: boolean;
    /** Something in Settings needs the user. */
    attention: boolean;
    onfold: () => void;
  } = $props();

  const accounts = live(() => ipc.financeQuery("accounts"), "finance");
  // The same as the number on "Needs you" in Import.
  const waiting = $derived.by(() => {
    if (!accounts.data) return 0;
    const { accounts: all, quality: q } = accounts.data;
    return q.heldStatements + q.matchesWaiting + q.uncheckedStatements + all.filter((a) => a.question).length;
  });
  const fold = $derived(folded ? "Show names" : "Hide names");
</script>

{#snippet item(kind: Page["kind"], name: string, Icon: typeof Settings, keys: string, note: string, badge: string)}
  {@const open = nav.page.kind === kind}
  <button
    type="button"
    class={[
      "relative flex h-9 w-full items-center gap-3 rounded-md px-3 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring",
      open ? "bg-sidebar-accent font-medium text-sidebar-accent-foreground" : "hover:bg-sidebar-accent/50",
    ]}
    aria-current={open ? "page" : undefined}
    aria-label={note ? `${name}, ${note}` : name}
    title={folded ? `${name} (${keys})` : keys}
    onclick={() => nav.go({ kind } as Page)}
  >
    <Icon class="size-4 shrink-0" />
    {#if !folded}<span class="flex-1 truncate">{name}</span>{/if}
    {#if note}
      <span
        class={[
          "rounded-full bg-primary text-xs leading-4 font-medium text-primary-foreground tabular-nums",
          badge && !folded ? "px-1.5" : "size-2",
          folded && "absolute top-1.5 right-1.5",
        ]}
      >
        {folded ? "" : badge}
      </span>
    {/if}
  </button>
{/snippet}

<nav
  aria-label="Main menu"
  class={["flex shrink-0 flex-col gap-0.5 border-r bg-sidebar p-2 text-sidebar-foreground", folded ? "w-[56px]" : "w-[232px]"]}
>
  <div class="mb-3 flex h-9 items-center justify-between">
    {#if !folded}<span class="font-display px-3 text-base font-semibold">zanto</span>{/if}
    <Button variant="ghost" size="icon" class="mx-auto {folded ? '' : 'mr-0'}" aria-label={fold} title="{fold} (⌘B)" onclick={onfold}>
      <PanelLeft />
    </Button>
  </div>
  {#each MENU as { kind, name, Icon }, i (kind)}
    {@const count = kind === "import" ? waiting : 0}
    {@render item(kind, name, Icon, `⌘${i + 1}`, count ? `${count} waiting for you` : "", String(count))}
  {/each}
  <div class="flex-1"></div>
  {@render item("settings", "Settings", Settings, "⌘,", attention ? "needs your attention" : "", "")}
</nav>
