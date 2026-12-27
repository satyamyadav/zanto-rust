<script lang="ts">
  import type { Snippet } from "svelte";
  import { announce } from "$lib/stores/toast.svelte";
  import Check from "@lucide/svelte/icons/check";

  type Run = (act: () => Promise<unknown>, done?: string | null) => Promise<void>;
  let { title, hint, children }: {
    title: string;
    hint?: string;
    /** The control. `run` does what it changes, and shows "Saved" or the error here.
     * `id` is the title's, to name the control. */
    children?: Snippet<[run: Run, id: string]>;
  } = $props();

  const id = $props.id();
  let done = $state<string | null>(null);
  let error = $state<string | null>(null);
  let timer: ReturnType<typeof setTimeout>;

  const run: Run = async (act, text = "Saved") => {
    clearTimeout(timer);
    done = error = null;
    try {
      await act();
      if (!text) return;
      done = text;
      announce(text);
      timer = setTimeout(() => (done = null), 3000);
    } catch (e) {
      error = String(e);
    }
  };
</script>

<!-- A wide control goes below the text when there is no room beside it. -->
<div class="flex flex-wrap items-center gap-x-6 gap-y-3 p-4">
  <div class="min-w-0 flex-[1_1_13rem] space-y-1">
    <div class="flex items-center gap-2">
      <h3 {id} class="font-sans font-medium">{title}</h3>
      {#if done}
        <span aria-hidden="true" class="flex items-center gap-1 text-xs text-success-soft-foreground">
          <Check class="size-3.5" />{done}
        </span>
      {/if}
    </div>
    {#if hint}<p class="break-words text-muted-foreground">{hint}</p>{/if}
    {#if error}<p role="alert" class="text-destructive-soft-foreground">{error}</p>{/if}
  </div>
  {#if children}<div class="flex shrink-0 flex-wrap items-center gap-2">{@render children(run, id)}</div>{/if}
</div>
