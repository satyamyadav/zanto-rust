<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import { toast, closeToast, undoLast } from "$lib/stores/toast.svelte";
  import X from "@lucide/svelte/icons/x";

  let mouse = $state(false);
  let focus = $state(false);
  // A new text begins again. WebKit doesn't say "leave" for a button that is gone.
  $effect(() => {
    toast.current;
    mouse = focus = false;
  });
  $effect(() => {
    if (!toast.current || mouse || focus) return;
    const timer = setTimeout(closeToast, 10_000);
    return () => clearTimeout(timer);
  });

  /** The button is gone afterwards, so the focus goes to the page. */
  async function undo() {
    await undoLast();
    if (document.activeElement === document.body) document.querySelector("h1")?.focus({ preventScroll: true });
  }
</script>

<div role="status" class="sr-only">{toast.spoken}</div>
{#if toast.current}
  <div
    role="group"
    aria-label="Last change"
    class="fixed bottom-[calc(max(var(--page-bar,0px),var(--side-bar,0px))+var(--ask-bar,0px)+1.25rem)] left-1/2 z-50 flex max-w-[90vw] -translate-x-1/2 items-center gap-3 rounded-lg border bg-popover py-2 pr-2 pl-4 text-sm shadow-lg"
    onmousemove={() => (mouse = true)}
    onmouseleave={() => (mouse = false)}
    onfocusin={() => (focus = true)}
    onfocusout={() => (focus = false)}
  >
    <span>{toast.current.text}</span>
    {#if toast.current.undo}<Button variant="outline" size="sm" title="⌘Z" onclick={undo}>Undo</Button>{/if}
    <Button variant="ghost" size="icon-sm" aria-label="Close" title="Close" onclick={closeToast}><X /></Button>
  </div>
{/if}
