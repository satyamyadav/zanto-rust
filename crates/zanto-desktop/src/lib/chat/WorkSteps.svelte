<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import type { Msg, ToolUse } from "$lib/ipc";
  import { assistant } from "$lib/stores/assistant.svelte";
  import { RUNNING } from "$lib/stores/chat.svelte";
  import { nav } from "$lib/stores/nav.svelte";
  import { declined, toolWords } from "$lib/toolwords";

  let { part }: { part: Msg } = $props();

  const line = $derived(part.tools.length ? [...new Set(part.tools.map(toolWords))].join(" · ") : "Thought about it");
  const busy = $derived(part.tools.some((t) => t.ok === RUNNING));
  const failed = $derived(part.tools.filter((t) => t.ok === false && !declined(t)).length);
  const blocked = $derived(part.tools.some((t) => t.ok === false && t.text.includes("has seen finance data")));
  const raw = (t: ToolUse) => `${JSON.stringify(t.args, null, 2)}\n\n${t.text}`;
</script>

<details class="text-muted-foreground">
  <summary class="cursor-pointer rounded-md outline-none focus-visible:ring-2 focus-visible:ring-ring">
    {line}{busy ? "…" : ""}{failed ? ` · ${failed} didn't work` : ""}
  </summary>
  <div class="mt-2 space-y-2 border-l-2 pl-3">
    {#if part.thinking}
      <details>
        <summary class="cursor-pointer">Thinking</summary>
        <p class="mt-1 whitespace-pre-wrap">{part.thinking}</p>
      </details>
    {/if}
    {#each part.tools as t (t.id)}
      <div>
        <p>{toolWords(t)}{t.ok === RUNNING ? "…" : ""}{t.ok === false && !declined(t) ? " (didn't work)" : ""}</p>
        <!-- What a tool was given and found has real amounts. -->
        {#if assistant.hideAmounts}
          <p class="text-xs">Amounts are hidden.</p>
        {:else}
          <details class="text-xs">
            <summary class="cursor-pointer">Details</summary>
            <pre class="mt-1 max-h-48 overflow-auto rounded-md bg-muted p-2 whitespace-pre-wrap">{raw(t)}</pre>
          </details>
        {/if}
      </div>
    {/each}
  </div>
</details>
{#if blocked}
  <div class="flex flex-wrap items-center gap-3 rounded-lg bg-warning-soft px-4 py-2 text-warning-soft-foreground">
    <p class="flex-1">This chat has seen your finances, so it can't open web pages. Start a new chat for that.</p>
    <Button variant="outline" size="sm" class="text-foreground" onclick={() => nav.go({ kind: "chat", chatId: null })}>New chat</Button>
  </div>
{/if}
