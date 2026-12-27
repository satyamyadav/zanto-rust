<script lang="ts" generics="T">
  import type { Snippet } from "svelte";
  import type { HTMLSelectAttributes } from "svelte/elements";
  import { cn } from "$lib/utils";
  import ChevronDown from "@lucide/svelte/icons/chevron-down";

  /** The Mac's own menu, in the look of the other fields. */
  let { value = $bindable(), class: className, children, ...rest }: Omit<HTMLSelectAttributes, "value"> & { value: T; children: Snippet } = $props();
</script>

<span class="relative block min-w-0">
  <select
    bind:value
    class={cn(
      "h-8 w-full appearance-none truncate rounded-lg border border-input bg-transparent pr-7 pl-2.5 outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 disabled:opacity-50 dark:bg-input/30 [&_option]:bg-popover [&_option]:text-popover-foreground",
      className,
    )}
    {...rest}
  >
    {@render children()}
  </select>
  <ChevronDown class="pointer-events-none absolute top-1/2 right-2 size-3.5 -translate-y-1/2 text-muted-foreground" />
</span>
