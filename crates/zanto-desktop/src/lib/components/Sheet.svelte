<script lang="ts">
  import type { Snippet } from "svelte";
  import { Dialog } from "bits-ui";
  import { Button } from "$lib/components/ui/button";
  import { answer, confirm } from "$lib/stores/confirm.svelte";
  import X from "@lucide/svelte/icons/x";

  let {
    open = $bindable(),
    title,
    changed = false,
    saveLabel = "Save",
    canSave = true,
    onsave,
    ondiscard,
    children,
    more,
  }: {
    open: boolean;
    title: string;
    /** Something was typed: closing asks first. */
    changed?: boolean;
    saveLabel?: string;
    canSave?: boolean;
    /** The sheet closes when it is done. If it throws, the sheet stays and shows why. */
    onsave?: () => Promise<unknown>;
    ondiscard?: () => void;
    children: Snippet;
    /** Other actions, at the bottom left. */
    more?: Snippet;
  } = $props();

  let saving = $state(false);
  let error = $state<string | null>(null);
  $effect(() => {
    if (open) error = null;
  });

  let form = $state<HTMLElement>();
  /** On the first field, not on ✕. */
  function focus(e: Event) {
    const first = form?.querySelector<HTMLElement>("input, select, textarea");
    if (!first) return;
    e.preventDefault();
    first.focus();
  }

  // A panel that is gone never asks, closes or discards. The dialog library can leave its
  // click-outside listener behind when a panel is left right after it opened.
  let shown = false;
  let asking = 0;
  $effect(() => {
    if (!open) return;
    shown = true;
    return () => {
      shown = false;
      // A question about it goes with it.
      if (asking) answer(false);
    };
  });

  async function close() {
    if (saving || !shown) return;
    if (changed) {
      const leave = { title: "Discard changes?", action: "Discard", cancel: "Keep editing", destructive: true };
      asking++;
      const yes = await confirm(leave);
      asking--;
      if (!yes) return;
    }
    ondiscard?.();
    open = false;
  }
  async function save(e: Event) {
    e.preventDefault();
    if (saving || !canSave || !onsave) return;
    saving = true;
    error = null;
    try {
      await onsave();
      open = false;
    } catch (e) {
      error = String(e);
    } finally {
      saving = false;
    }
  }
</script>

<Dialog.Root bind:open={() => open, (o) => { if (!o) close(); }}>
  <Dialog.Portal>
    <Dialog.Overlay class="fixed inset-0 z-50 bg-black/40" />
    <Dialog.Content
      class="fixed inset-y-0 right-0 z-50 w-[400px] max-w-[90vw] border-l bg-card text-sm shadow-xl outline-none"
      onOpenAutoFocus={focus}
    >
      <form bind:this={form} class="flex h-full flex-col" onsubmit={save} novalidate>
        <div class="flex items-center justify-between border-b px-5 py-3">
          <Dialog.Title class="text-base font-semibold">{title}</Dialog.Title>
          <Button variant="ghost" size="icon-sm" aria-label="Close" title="Close" onclick={close}><X /></Button>
        </div>
        <div class="min-h-0 flex-1 overflow-y-auto p-5">
          {@render children()}
        </div>
        {#if error}<div role="alert" class="px-5 pb-3 text-destructive">{error}</div>{/if}
        {#if onsave || more}
          <div class="flex items-center gap-2 border-t px-5 py-3">
            {@render more?.()}
            {#if onsave}
              <Button variant="ghost" class="ml-auto" onclick={close}>Cancel</Button>
              <Button type="submit" disabled={!canSave || saving}>{saving ? "Saving…" : saveLabel}</Button>
            {/if}
          </div>
        {/if}
      </form>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>
