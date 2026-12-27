<script lang="ts">
  import { tick, untrack, type Component } from "svelte";
  import { ipc } from "$lib/ipc";
  import { live } from "$lib/stores/live.svelte";
  import { nav, type Page } from "$lib/stores/nav.svelte";
  import { undoLast } from "$lib/stores/toast.svelte";
  import LeftMenu, { MENU } from "./LeftMenu.svelte";
  import ErrorState from "./ErrorState.svelte";
  import Loading from "./Loading.svelte";
  import Overview from "$lib/finance/Overview.svelte";
  import Transactions from "$lib/finance/Transactions.svelte";
  import Accounts from "$lib/finance/Accounts.svelte";
  import Budgets from "$lib/finance/Budgets.svelte";
  import Import from "$lib/finance/Import.svelte";
  import Categories from "$lib/finance/Categories.svelte";
  import FirstStart from "$lib/finance/FirstStart.svelte";
  import Notice from "$lib/pages/settings/Notice.svelte";
  import Settings from "$lib/pages/settings/Settings.svelte";
  import Trouble from "$lib/pages/settings/Trouble.svelte";

  const PAGES: Record<Page["kind"], Component<any>> = {
    overview: Overview,
    transactions: Transactions,
    accounts: Accounts,
    budgets: Budgets,
    import: Import,
    categories: Categories,
    first_start: FirstStart,
    settings: Settings,
  };

  // ── Start ──
  const start = live(ipc.startState, "settings");
  let ready = $state(false);
  $effect(() => {
    if (start.data?.state === "ok") untrack(first);
  });
  /** Which page comes first. */
  async function first() {
    if (ready) return;
    // If this fails, the pages say so.
    const accounts = await ipc.financeQuery("accounts").catch(() => null);
    if (accounts?.accounts.length === 0) nav.replace({ kind: "first_start" });
    ready = true;
  }

  // ── Menu ──
  const FOLDED = "zanto-menu-folded";
  let folded = $state(localStorage.getItem(FOLDED) === "1");
  function fold() {
    folded = !folded;
    localStorage.setItem(FOLDED, folded ? "1" : "0");
  }

  // ── A new page: focus on its title, scrolled to where it was ──
  let main = $state<HTMLElement>();
  /** Where it still has to scroll to. */
  let target: number | null = null;
  /** What scrolls: the page, or on a page with `data-fill` that part of it, which takes the free height. */
  const scroller = () => main?.querySelector<HTMLElement>("[data-fill]") ?? main;
  nav.scrollFrom(() => target ?? scroller()?.scrollTop ?? 0);
  $effect(() => {
    nav.visit;
    if (!main) return;
    const [area, top] = [main, untrack(() => nav.scroll)];
    let stop = () => {};
    target = top;
    const there = () => {
      const box = scroller()!;
      box.scrollTop = top;
      return box.scrollTop >= top - 1;
    };
    tick().then(() => {
      area.querySelector<HTMLElement>("h1")?.focus({ preventScroll: true });
      if (there()) return void (target = null);
      // The content isn't loaded yet: try again as it grows, unless the user scrolls.
      const grown = new MutationObserver(() => there() && stop());
      grown.observe(area, { childList: true, subtree: true });
      const events = ["wheel", "keydown", "pointerdown"];
      stop = () => {
        target = null;
        grown.disconnect();
        events.forEach((e) => removeEventListener(e, stop));
      };
      events.forEach((e) => addEventListener(e, stop));
    });
    return () => stop();
  });

  // Other filters, another tab: from the top.
  $effect(() => {
    nav.page;
    if (!main) return;
    scroller()!.scrollTop = 0;
    // Another page of a list: only the list begins again.
    if (!("part" in nav.page)) main.scrollTop = 0;
  });

  // ── Keys ──
  const mac = /Mac/.test(navigator.platform);
  function onkeydown(e: KeyboardEvent) {
    // Not ⌃⌘F: full screen.
    const command = mac ? e.metaKey && !e.ctrlKey : e.ctrlKey;
    if (!command || e.shiftKey || e.altKey || !ready) return;
    // A dialog has to be answered first.
    if (document.querySelector("[role=dialog]")) return;
    const typing = (e.target as Element).closest?.("input:not([type=checkbox], [type=radio]), textarea, [contenteditable]");
    const search = main?.querySelector<HTMLInputElement>("input[type=search]");
    const page = MENU[Number(e.key) - 1];
    if (page) nav.go({ kind: page.kind });
    else if (e.key === ",") nav.go({ kind: "settings" });
    else if (e.key === "b") fold();
    else if (e.key === "[") nav.back();
    else if (e.key === "]") nav.forward();
    else if (e.key === "f" && search) {
      // In a low window it is scrolled away.
      if (main) main.scrollTop = 0;
      search.select();
    }
    else if (e.key === "z" && !typing) undoLast();
    else return;
    e.preventDefault();
  }
</script>

<svelte:window {onkeydown} />

<div class="flex h-screen bg-background text-sm text-foreground">
  {#if ready && start.data}
    <LeftMenu {folded} attention={start.data.settings !== "ok"} onfold={fold} />
    <div class="flex min-w-0 flex-1 flex-col">
      <main bind:this={main} aria-labelledby="page-title" class="min-h-0 flex-1 scroll-pt-(--page-header) overflow-y-auto">
        <div class="@container mx-auto max-w-[1120px] px-6 pb-6 has-[[data-fill]]:flex has-[[data-fill]]:h-full has-[[data-fill]]:flex-col">
          <div class="*:first:mt-6"><Notice start={start.data} /></div>
          {#key nav.page.kind}
            {@const View = PAGES[nav.page.kind]}
            <svelte:boundary onerror={(e) => console.error(e)}>
              <View page={nav.page} />
              {#snippet failed(_, reset)}
                <div class="pt-6"><ErrorState text="This page has stopped working." onretry={reset} /></div>
              {/snippet}
            </svelte:boundary>
          {/key}
        </div>
      </main>
      <!-- For `PageBar`. -->
      <div id="page-bar"></div>
    </div>
  {:else}
    <main class="m-auto w-full max-w-lg p-6">
      {#if start.error}
        <ErrorState text={start.error} onretry={start.reload} />
      {:else if start.data && start.data.state !== "ok"}
        <Trouble start={start.data} onretry={start.reload} />
      {:else}
        <Loading />
      {/if}
    </main>
  {/if}
</div>
