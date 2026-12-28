<script lang="ts">
  import { ipc, type Picture } from "$lib/ipc";
  import { openFile, openLink } from "$lib/links.svelte";
  import { parse, paths, plain, web, type Token, type Tokens } from "$lib/markdown";
  import { say } from "$lib/stores/toast.svelte";
  import CodeBlock from "./CodeBlock.svelte";

  /** `from`: where a picture may be loaded for. None if the chat has seen finance data. */
  let { text, from = null, live = false }: { text: string; from?: string | null; live?: boolean } = $props();

  const tokens = $derived(parse(text));
  let files = $state<string[]>([]);
  // Once per message, when it has all arrived.
  $effect(() => {
    if (live) return;
    const asked = paths(text);
    if (asked.length) void ipc.whichExist(asked).then((found) => (files = found), () => {});
  });
  let pictures = $state<Record<string, Picture>>({});
  async function load(url: string) {
    try {
      pictures[url] = await ipc.loadRemoteImage(url, { chatId: from! });
    } catch (e) {
      say(String(e));
    }
  }
</script>

{#snippet inline(list: Token[])}
  {#each list as t}
    {#if t.type === "strong"}<strong class="font-semibold">{@render inline(t.tokens ?? [])}</strong>
    {:else if t.type === "em"}<em>{@render inline(t.tokens ?? [])}</em>
    {:else if t.type === "del"}<del>{@render inline(t.tokens ?? [])}</del>
    {:else if t.type === "br"}<br />
    {:else if t.type === "codespan"}
      {#if files.includes(t.text)}<button type="button" class="font-mono text-[0.9em] break-all text-primary underline" onclick={() => openFile(t.text)}>{t.text}</button>
      {:else}<code class="rounded bg-muted px-1 font-mono text-[0.9em] break-words">{t.text}</code>{/if}
    {:else if t.type === "link"}
      {@const url = web(t.href)}
      {#if url}<button type="button" class="text-left text-primary underline" title={url.href} onclick={() => openLink(url)}>{@render inline(t.tokens ?? [])}</button>
      {:else}{@render inline(t.tokens ?? [])}{/if}
    {:else if t.type === "image"}
      {@const url = web(t.href)}
      {#if url && pictures[url.href]}
        <img class="max-w-full rounded-lg" alt={t.text} src="data:{pictures[url.href].mime};base64,{pictures[url.href].data}" />
      {:else}
        <span class="my-1 inline-flex flex-wrap items-center gap-2 rounded-lg bg-muted px-3 py-2 text-muted-foreground">
          {#if url && from}
            Picture from {url.host}
            <button type="button" class="font-medium text-foreground underline" onclick={() => load(url.href)}>Load</button>
          {:else}Picture: <span class="break-all">{t.href}</span>{/if}
        </span>
      {/if}
    {:else if "tokens" in t && t.tokens}{@render inline(t.tokens)}
    {:else}{plain("text" in t ? String(t.text) : t.raw)}{/if}
  {/each}
{/snippet}

{#snippet blocks(list: Token[])}
  {#each list as t}
    {#if t.type === "paragraph"}<p>{@render inline(t.tokens ?? [])}</p>
    {:else if t.type === "heading"}<h3 class={t.depth < 3 ? "text-base font-semibold" : "font-semibold"}>{@render inline(t.tokens ?? [])}</h3>
    {:else if t.type === "code"}<CodeBlock text={t.text} />
    {:else if t.type === "blockquote"}<blockquote class="space-y-2 border-l-2 pl-3 text-muted-foreground">{@render blocks(t.tokens ?? [])}</blockquote>
    {:else if t.type === "hr"}<hr />
    {:else if t.type === "list"}
      <svelte:element this={t.ordered ? "ol" : "ul"} start={t.ordered ? t.start || 1 : undefined} class={["space-y-1 pl-5", t.ordered ? "list-decimal" : "list-disc"]}>
        {#each (t as Tokens.List).items as item}<li class="space-y-1">{@render blocks(item.tokens)}</li>{/each}
      </svelte:element>
    {:else if t.type === "table"}
      <div class="overflow-x-auto">
        <table class="w-full border-collapse">
          <thead><tr class="border-b">{#each (t as Tokens.Table).header as cell}<th class="px-2 py-1 text-left font-medium">{@render inline(cell.tokens)}</th>{/each}</tr></thead>
          <tbody>
            {#each (t as Tokens.Table).rows as row}
              <tr class="border-b last:border-0">{#each row as cell}<td class="px-2 py-1">{@render inline(cell.tokens)}</td>{/each}</tr>
            {/each}
          </tbody>
        </table>
      </div>
    {:else if t.type === "text"}<p>{@render inline(t.tokens ?? [t])}</p>
    {:else if t.type === "html"}<p class="whitespace-pre-wrap">{t.text}</p>
    {:else if t.type !== "space" && t.type !== "def"}{@render inline([t])}{/if}
  {/each}
{/snippet}

<div class="space-y-3 leading-relaxed break-words">{@render blocks(tokens)}</div>
