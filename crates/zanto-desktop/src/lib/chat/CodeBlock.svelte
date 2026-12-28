<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import { copy } from "$lib/links.svelte";
  import Copy from "@lucide/svelte/icons/copy";

  let { text }: { text: string } = $props();
</script>

<div class="relative">
  <pre class="overflow-x-auto rounded-lg bg-muted p-3 pr-12 font-mono text-xs leading-relaxed"><code>{text}</code></pre>
  <Button variant="ghost" size="icon-sm" class="absolute top-1.5 right-1.5" aria-label="Copy code" title="Copy code" onclick={() => copy(text)}>
    <Copy />
  </Button>
</div>
