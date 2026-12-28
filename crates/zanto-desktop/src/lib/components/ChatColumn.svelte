<script lang="ts" module>
  const [MIN, FIRST] = [360, 420];
  const WIDTH = "zanto-chat-width";
</script>

<script lang="ts">
  import { nav } from "$lib/stores/nav.svelte";
  import PageArea from "./PageArea.svelte";

  /** The chat, between the menu and the app column. */
  let { room }: {
    /** The width for both columns. */
    room: number;
  } = $props();

  const shown = $derived(nav.shows("chat"));
  const beside = $derived(shown && nav.shows("page"));

  /** As last chosen. */
  let chosen = $state(Number(localStorage.getItem(WIDTH)) || FIRST);
  const most = $derived(Math.max(MIN, Math.floor(room / 2)));
  const fit = (width: number) => Math.round(Math.max(MIN, Math.min(width, most)));
  const width = $derived(fit(chosen));

  let column = $state<HTMLElement>();
  function drag(e: PointerEvent) {
    const handle = e.currentTarget as HTMLElement;
    if (handle.hasPointerCapture(e.pointerId)) chosen = fit(e.clientX - column!.getBoundingClientRect().left);
  }
  const save = () => localStorage.setItem(WIDTH, String(chosen));
  function arrows(e: KeyboardEvent) {
    const by = { ArrowLeft: -24, ArrowRight: 24 }[e.key];
    if (!by) return;
    e.preventDefault();
    chosen = fit(width + by);
    save();
  }
</script>

<!-- A column out of view keeps its size, and so its reading position. -->
<section
  bind:this={column}
  aria-label="Chat"
  data-column="chat"
  class={[
    "flex min-h-0 min-w-0 flex-col bg-background",
    beside ? "relative shrink-0 border-r" : "flex-1",
    !shown && "invisible absolute inset-y-0 left-0 **:transition-none!",
  ]}
  style:width={nav.narrow ? (shown ? null : "100%") : nav.shows("page") ? `${width}px` : shown ? null : "100%"}
>
  <PageArea place={nav.chat} />
  {#if beside}
    <!-- A separator that moves is a control. -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
    <div
      role="separator"
      tabindex="0"
      aria-orientation="vertical"
      aria-label="Width of the chat"
      aria-valuenow={width}
      aria-valuemin={MIN}
      aria-valuemax={most}
      class="absolute inset-y-0 -right-1 z-30 w-2 cursor-col-resize touch-none outline-none hover:bg-primary/20 focus-visible:bg-primary/40"
      onpointerdown={(e) => { e.preventDefault(); e.currentTarget.setPointerCapture(e.pointerId); }}
      onpointermove={drag}
      onlostpointercapture={save}
      onkeydown={arrows}
    ></div>
  {/if}
</section>
