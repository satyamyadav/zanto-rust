<script lang="ts" module>
  /** To the title of the page, or to the field it is there for. */
  export const focusPage = (area: ParentNode | null | undefined) =>
    (area?.querySelector<HTMLElement>("[data-focus]") ?? area?.querySelector<HTMLElement>("[data-title]"))?.focus({ preventScroll: true });
</script>

<script lang="ts">
  import { onDestroy, tick, untrack, type Component, type Snippet } from "svelte";
  import { Button } from "$lib/components/ui/button";
  import { nav, setPlace, type Page, type Place } from "$lib/stores/nav.svelte";
  import ArrowLeft from "@lucide/svelte/icons/arrow-left";
  import ErrorState from "./ErrorState.svelte";
  import Chat from "$lib/chat/Chat.svelte";
  import Overview from "$lib/finance/Overview.svelte";
  import Transactions from "$lib/finance/Transactions.svelte";
  import Accounts from "$lib/finance/Accounts.svelte";
  import Budgets from "$lib/finance/Budgets.svelte";
  import Import from "$lib/finance/Import.svelte";
  import Categories from "$lib/finance/Categories.svelte";
  import FirstStart from "$lib/finance/FirstStart.svelte";
  import CardBeside from "$lib/pages/CardBeside.svelte";
  import Library from "$lib/pages/Library.svelte";
  import Settings from "$lib/pages/settings/Settings.svelte";
  import Setup from "$lib/pages/Setup.svelte";

  /** One column: a page that scrolls, with its bar below. */
  let { place: given, above }: { place: Place; above?: Snippet } = $props();
  // One area, one place.
  // svelte-ignore state_referenced_locally
  const place = given;
  setPlace(place);

  const PAGES: Record<Page["kind"], Component<any>> = {
    overview: Overview,
    transactions: Transactions,
    accounts: Accounts,
    budgets: Budgets,
    import: Import,
    categories: Categories,
    card: CardBeside,
    library: Library,
    settings: Settings,
    setup: Setup,
    first_start: FirstStart,
    chat: Chat,
  };

  const main = place.id === "page";
  let area = $state<HTMLElement>();
  /** Where it still has to scroll to. */
  let target: number | null = null;
  /** What scrolls: the page, or on a page with `data-fill` that part of it, which takes the free height. */
  const scroller = () => area?.querySelector<HTMLElement>("[data-fill]") ?? area;
  place.scrollFrom(() => target ?? scroller()?.scrollTop ?? 0);
  onDestroy(() => place.scrollFrom(null));

  /** The assistant may open a page while the user writes in the chat. */
  const writingElsewhere = () => {
    const now = document.activeElement;
    return main && !!now?.matches("input, textarea, [contenteditable]") && !area?.parentElement?.contains(now);
  };

  // ── A new page: focus on its title, scrolled to where it was ──
  $effect(() => {
    place.visit;
    if (!area) return;
    const [box, top] = [area, untrack(() => place.scroll)];
    let stop = () => {};
    target = top;
    const there = () => {
      const box = scroller()!;
      box.scrollTop = top;
      return box.scrollTop >= top - 1;
    };
    // At the start the cursor is on the page, not in the chat.
    const first = !main && !untrack(() => place.visit);
    tick().then(() => {
      if (!first && !writingElsewhere()) focusPage(box.parentElement);
      if (there()) return void (target = null);
      // The content isn't loaded yet: try again as it grows, unless the user scrolls.
      const grown = new MutationObserver(() => there() && stop());
      grown.observe(box, { childList: true, subtree: true });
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

  // Asked for what is shown already.
  $effect(() => {
    if (place.refocus) tick().then(() => focusPage(area?.parentElement));
  });

  // Other filters, another tab: from the top.
  $effect(() => {
    place.page;
    if (!area) return;
    scroller()!.scrollTop = 0;
    // Another page of a list: only the list begins again.
    if (!("part" in place.page)) area.scrollTop = 0;
  });
</script>

<div class="flex h-full min-h-0 min-w-0 flex-1 flex-col">
  {#if main && nav.fromChat}
    <div class="border-b px-4 py-1">
      <Button variant="ghost" size="sm" onclick={() => nav.back()}><ArrowLeft /> Previous page</Button>
    </div>
  {/if}
  <svelte:element
    this={main ? "main" : "div"}
    bind:this={area}
    data-area
    aria-labelledby={main ? "page-title" : undefined}
    class="min-h-0 flex-1 scroll-pt-(--page-header) overflow-y-auto"
  >
    <div class={["@container mx-auto has-[[data-fill]]:flex has-[[data-fill]]:h-full has-[[data-fill]]:flex-col", main ? "max-w-[1120px] px-6 pb-6" : "max-w-[792px] px-4 pb-2"]}>
      {@render above?.()}
      {#key place.page.kind}
        {@const View = PAGES[place.page.kind]}
        <svelte:boundary onerror={(e) => console.error(e)}>
          <View page={place.page} />
          {#snippet failed(_, reset)}
            <div class="pt-6"><ErrorState text="This page has stopped working." onretry={reset} /></div>
          {/snippet}
        </svelte:boundary>
      {/key}
    </div>
  </svelte:element>
  <!-- For `PageBar`. -->
  <div id="{place.id}-bar"></div>
</div>
