<script lang="ts">
  import type { Snippet } from "svelte";
  import { Button } from "$lib/components/ui/button";
  import { usePlace } from "$lib/stores/nav.svelte";
  import ArrowLeft from "@lucide/svelte/icons/arrow-left";

  let { title, back, action, children, stay }: {
    title: string;
    /** The page above this one. */
    back?: { name: string; go: () => void };
    /** The one main action of the page. */
    action?: Snippet;
    /** Filters. */
    children?: Snippet;
    /** Tabs, or the buttons that finish a job: they stay in view even where the rest has no room. */
    stay?: Snippet;
  } = $props();

  const place = usePlace();

  // The header stays in view while the page scrolls, unless it takes more than a third of the window.
  let header = $state<HTMLElement>();
  let height = $state(0);
  let foot = $state(0);
  let room = $state(0);
  const shown = $derived(height <= room / 3 ? height : foot);
  // For what else stays in view, and so that nothing is scrolled to behind the header.
  $effect(() => header?.closest<HTMLElement>("[data-area]")?.style.setProperty("--page-header", `${shown}px`));
</script>

<svelte:window bind:innerHeight={room} />

<header
  bind:this={header}
  bind:offsetHeight={height}
  style:top="{shown - height}px"
  class="sticky z-20 -mx-6 mb-2 bg-background px-6 pt-6"
>
  <div class="space-y-4 pb-4">
    <div>
      {#if back}<Button variant="ghost" size="sm" class="mb-2 -ml-2" onclick={back.go}><ArrowLeft /> {back.name}</Button>{/if}
      <div class="flex min-h-8 flex-wrap items-center justify-between gap-x-4 gap-y-2">
        <!-- The window moves the focus here when the page changes. -->
        <h1 id="{place.id}-title" tabindex="-1" class="max-w-full text-[1.375rem] leading-tight font-semibold break-words outline-none">{title}</h1>
        {@render action?.()}
      </div>
    </div>
    {@render children?.()}
  </div>
  {#if stay}<div bind:offsetHeight={foot} class="pb-4">{@render stay()}</div>{/if}
</header>
