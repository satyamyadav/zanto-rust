<script lang="ts">
  import type { Snippet } from "svelte";

  let { title, action, children }: {
    title: string;
    /** The one main action of the page. */
    action?: Snippet;
    /** Filters. */
    children?: Snippet;
  } = $props();
</script>

<header class="mb-6 space-y-4">
  <div class="flex min-h-8 items-center justify-between gap-4">
    <!-- The window moves the focus here when the page changes. -->
    <h1 id="page-title" tabindex="-1" class="text-[1.375rem] leading-tight font-semibold outline-none">{title}</h1>
    {@render action?.()}
  </div>
  {@render children?.()}
</header>
