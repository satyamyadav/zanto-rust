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
  import ChatList from "$lib/chat/ChatList.svelte";
  import { assistant } from "$lib/stores/assistant.svelte";
  import { chats } from "$lib/stores/chats.svelte";
  import { live } from "$lib/stores/live.svelte";
  import { nav } from "$lib/stores/nav.svelte";
  import AppWindow from "@lucide/svelte/icons/app-window";
  import Library from "@lucide/svelte/icons/library";
  import MessageSquare from "@lucide/svelte/icons/message-square";
  import PanelLeft from "@lucide/svelte/icons/panel-left";
  import Settings from "@lucide/svelte/icons/settings";
  import Sparkles from "@lucide/svelte/icons/sparkles";
  import SquarePen from "@lucide/svelte/icons/square-pen";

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
  const settings = live(ipc.getSettings, "settings");
  $effect(() => {
    const now = settings.data?.assistant;
    if (now) assistant.on = now.on && !!now.model;
  });
  const fold = $derived(folded ? "Show names" : "Hide names");
</script>

{#snippet item(page: Page, name: string, Icon: typeof Settings, keys = "", note = "", badge = "")}
  {@const open = nav.page.kind === page.kind}
  <button
    type="button"
    class={[
      "relative flex h-9 w-full items-center gap-3 rounded-md px-3 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring",
      open ? "bg-sidebar-accent font-medium text-sidebar-accent-foreground" : "hover:bg-sidebar-accent/50",
    ]}
    aria-current={open ? "page" : undefined}
    aria-label={note ? `${name}, ${note}` : name}
    title={(folded ? [name, keys && `(${keys})`].filter(Boolean).join(" ") : keys) || undefined}
    onclick={() => nav.go(page)}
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
  <div class={["mb-3 flex items-center", folded ? "flex-col" : "h-9"]}>
    {#if !folded}<span class="font-display flex-1 px-3 text-base font-semibold">zanto</span>{/if}
    <!-- Either column can be hidden. With room for one, the window has a switch instead. -->
    {#if nav.hasChat && !nav.narrow}
      {#each [["chat", "chat", MessageSquare], ["page", "page", AppWindow]] as const as [column, name, Icon]}
        {@const text = `${nav.hidden === column ? "Show" : "Hide"} ${name}`}
        <Button
          variant="ghost"
          size="icon"
          class={nav.hidden === column ? "text-muted-foreground opacity-60" : ""}
          aria-label={text}
          title={text}
          onclick={() => nav.hide(nav.hidden === column ? null : column)}
        >
          <Icon />
        </Button>
      {/each}
    {/if}
    <Button variant="ghost" size="icon" aria-label={fold} title="{fold} (⌘B)" onclick={onfold}>
      <PanelLeft />
    </Button>
  </div>
  {#if assistant.on}{@render item({ kind: "chat", chatId: null }, "New chat", SquarePen)}{/if}
  {#each MENU as { kind, name, Icon }, i (kind)}
    {@const count = kind === "import" ? waiting : 0}
    {@render item({ kind }, name, Icon, `⌘${i + 1}`, count ? `${count} waiting for you` : "", String(count))}
  {/each}
  <!-- Without the assistant there is nothing to save there. -->
  {#if assistant.on || assistant.saved}{@render item({ kind: "library" }, "Library", Library)}{/if}
  <!-- Chats stay readable with the assistant off. -->
  {#if (assistant.on || chats.all) && !folded}<ChatList />{:else}<div class="flex-1"></div>{/if}
  {#if !assistant.on}{@render item({ kind: "setup" }, "Turn on the assistant", Sparkles)}{/if}
  {@render item({ kind: "settings" }, "Settings", Settings, "⌘,", attention ? "needs your attention" : "", "")}
</nav>
