<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";

  let { text, line = false, onretry }: {
    /** What happened. */
    text: string;
    /** One line above content that is still there. */
    line?: boolean;
    onretry: () => unknown;
  } = $props();
</script>

<div
  role="alert"
  class={line
    ? "mb-4 flex items-center gap-3 rounded-lg bg-destructive-soft px-4 py-2 text-destructive-soft-foreground"
    : "flex flex-col items-center gap-4 px-6 py-16 text-center"}
>
  <TriangleAlert class={line ? "size-4 shrink-0" : "size-6 text-destructive"} />
  <p class={line ? "flex-1" : "max-w-md"}>{text}</p>
  <Button variant="outline" size="sm" class="text-foreground" onclick={() => onretry()}>Try again</Button>
</div>
