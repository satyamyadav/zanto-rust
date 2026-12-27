<script lang="ts">
  import type { Snippet } from "svelte";
  import { cn } from "$lib/utils";

  let { title, action, class: className, children }: { title: string; action?: Snippet; class?: string; children: Snippet } = $props();
</script>

<section aria-label={title} class={cn("min-w-0 rounded-xl border bg-card p-4", className)}>
  <div class="mb-3 flex min-h-7 items-center justify-between gap-3">
    <h2 class="text-base font-semibold outline-none">{title}</h2>
    {@render action?.()}
  </div>
  {@render children()}
</section>
