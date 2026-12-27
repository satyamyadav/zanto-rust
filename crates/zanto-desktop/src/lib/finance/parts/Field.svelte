<script lang="ts">
  import type { Snippet } from "svelte";

  /** One question of a form. `hint` and `error` are outside the label, so that they aren't its name. */
  let { label, hint, error, children }: { label: string; hint?: string; error?: string | false | null; children: Snippet } = $props();
</script>

<div class="min-w-0 space-y-1 dark:scheme-dark">
  <label class="block space-y-1">
    <span class="block font-medium">{label}</span>
    {@render children()}
  </label>
  {#if error}
    <p role="alert" class="text-xs text-destructive-soft-foreground">{error}</p>
  {:else if hint}
    <p class="text-xs text-muted-foreground">{hint}</p>
  {/if}
</div>
