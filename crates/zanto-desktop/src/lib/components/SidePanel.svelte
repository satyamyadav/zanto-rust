<script lang="ts" module>
  const [MIN, MIN_MAIN, MOST] = [360, 480, 0.65];
  const WIDTH = "zanto-side-width";
  /** With less room than this, the panel covers the chat. */
  export const BOTH = MIN + MIN_MAIN;
</script>

<script lang="ts">
  import { tick } from "svelte";
  import { Button } from "$lib/components/ui/button";
  import { nav } from "$lib/stores/nav.svelte";
  import ArrowLeft from "@lucide/svelte/icons/arrow-left";
  import X from "@lucide/svelte/icons/x";
  import PageArea, { focusPage } from "./PageArea.svelte";

  /** A page beside a chat. */
  let { side, room, covers }: {
    side: NonNullable<typeof nav.side>;
    /** The width for the chat and this panel. */
    room: number;
    /** There is no room for both: the chat is behind this panel. */
    covers: boolean;
  } = $props();

  /** Its part of the room, as last chosen. */
  let share = $state(Number(localStorage.getItem(WIDTH)) || 0.45);
  const most = $derived(Math.min(room * MOST, room - MIN_MAIN));
  const fit = (width: number) => Math.round(Math.max(MIN, Math.min(width, most)));
  const width = $derived(fit(share * room));

  let panel = $state<HTMLElement>();
  function drag(e: PointerEvent) {
    const handle = e.currentTarget as HTMLElement;
    if (handle.hasPointerCapture(e.pointerId)) share = fit(panel!.getBoundingClientRect().right - e.clientX) / room;
  }
  const save = () => localStorage.setItem(WIDTH, String(share));
  function arrows(e: KeyboardEvent) {
    const by = { ArrowLeft: 24, ArrowRight: -24 }[e.key];
    if (!by) return;
    e.preventDefault();
    share = fit(width + by) / room;
    save();
  }

  async function close() {
    nav.closeSide();
    await tick();
    focusPage(document.querySelector("main")?.parentElement);
  }
  function onkeydown(e: KeyboardEvent) {
    // In a field, Esc belongs to the field.
    if (e.key === "Escape" && !e.defaultPrevented && !(e.target as Element).closest("input, select, textarea")) close();
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<aside
  bind:this={panel}
  aria-labelledby="side-title"
  class={["flex flex-col bg-background", covers ? "absolute inset-0 z-30" : "relative shrink-0 border-l"]}
  style:width={covers ? undefined : `${width}px`}
  {onkeydown}
>
  {#if !covers}
    <!-- A separator that can be moved takes the focus. -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
    <div
      role="separator"
      tabindex="0"
      aria-orientation="vertical"
      aria-label="Width of the side panel"
      aria-valuenow={width}
      aria-valuemin={MIN}
      aria-valuemax={Math.round(most)}
      class="absolute inset-y-0 -left-1 z-30 w-2 cursor-col-resize touch-none outline-none hover:bg-primary/20 focus-visible:bg-primary/40"
      onpointerdown={(e) => { e.preventDefault(); e.currentTarget.setPointerCapture(e.pointerId); }}
      onpointermove={drag}
      onlostpointercapture={save}
      onkeydown={arrows}
    ></div>
  {/if}
  <div class="flex h-12 shrink-0 items-center gap-1 border-b px-4">
    {#if covers}<Button variant="ghost" size="sm" onclick={close}><ArrowLeft /> Back to chat</Button>{/if}
    {#if side.canGoBack}
      <Button variant="ghost" size={covers ? "sm" : "icon-sm"} aria-label="Previous page" title="Previous page" onclick={() => side.back()}>
        {#if covers}Previous page{:else}<ArrowLeft />{/if}
      </Button>
    {/if}
    <!-- A card stays with its chat. -->
    {#if side.page.kind !== "card"}<Button variant="ghost" size="sm" class="ml-auto" onclick={() => nav.go(side.page)}>Open as page</Button>
    {:else}<span class="ml-auto"></span>{/if}
    {#if !covers}<Button variant="ghost" size="icon-sm" aria-label="Close the side panel" title="Close" onclick={close}><X /></Button>{/if}
  </div>
  <div class="min-h-0 flex-1">
    {#key side}<PageArea place={side} />{/key}
  </div>
</aside>
