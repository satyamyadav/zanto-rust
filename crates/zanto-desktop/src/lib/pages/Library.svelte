<script lang="ts">
  import Body from "$lib/cards/Body.svelte";
  import { copyText, fits, shown } from "$lib/cards/shape";
  import EmptyState from "$lib/components/EmptyState.svelte";
  import Loaded from "$lib/components/Loaded.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import { Button } from "$lib/components/ui/button";
  import { day } from "$lib/format";
  import { ipc, type LibraryItem, type LibraryKind } from "$lib/ipc";
  import { assistant } from "$lib/stores/assistant.svelte";
  import { usePlace, type Page } from "$lib/stores/nav.svelte";
  import { live } from "$lib/stores/live.svelte";
  import { say } from "$lib/stores/toast.svelte";
  import Braces from "@lucide/svelte/icons/braces";
  import ChartColumn from "@lucide/svelte/icons/chart-column";
  import FileText from "@lucide/svelte/icons/file-text";
  import Globe from "@lucide/svelte/icons/globe";
  import Image from "@lucide/svelte/icons/image";
  import LibraryIcon from "@lucide/svelte/icons/library";
  import List from "@lucide/svelte/icons/list";
  import Table2 from "@lucide/svelte/icons/table-2";

  let { page }: { page: Extract<Page, { kind: "library" }> } = $props();
  const place = usePlace();

  const KINDS: Record<string, [name: string, icon: typeof Braces]> = {
    text: ["Text", FileText],
    html: ["Page", Globe],
    table: ["Table", Table2],
    chart: ["Chart", ChartColumn],
    metric: ["Numbers", Braces],
    list: ["List", List],
    facts: ["Facts", List],
    image: ["Picture", Image],
  };
  const about = (kind: string) => KINDS[kind] ?? KINDS.text;

  let search = $state("");
  let kind = $state("");
  let most = $state(50);
  const list = live(() => ipc.listLibrary({ search, kind: (kind || undefined) as LibraryKind | undefined, offset: 0, limit: most }), "library");
  // One item that can't be read doesn't take the page with it.
  const open = live(async () => {
    if (page.itemId === undefined) return null;
    try {
      return { item: await ipc.readLibrary(page.itemId), error: null };
    } catch (e) {
      return { item: null, error: String(e) };
    }
  }, "library");
  const item = $derived(open.data?.item?.id === page.itemId ? open.data?.item : null);

  const chat = (id: string | null) => (id ? assistant.threads.find((t) => t.id === id) : undefined);
  const when = (time: number) => day(new Date(time * 1000).toLocaleDateString("sv"));
  const back = () => place.go({ kind: "library" });

  async function attempt(act: () => Promise<unknown>) {
    try {
      await act();
    } catch (e) {
      say(String(e));
    }
  }
  const rename = (id: number, field: HTMLInputElement, old: string) => {
    const title = field.value.trim();
    if (!title) field.value = old;
    else if (title !== old) attempt(() => ipc.renameLibrary(id, title));
  };
  const saveCopy = (id: number) =>
    attempt(async () => {
      const file = await ipc.exportLibrary(id);
      if (file) say(`Saved as ${file.path}`);
    });
  const copy = (kind: string, content: unknown) =>
    attempt(async () => {
      await navigator.clipboard.writeText(copyText(shown(kind, content)));
      say("Copied");
    });
  const remove = (of: LibraryItem) =>
    attempt(async () => {
      await ipc.deleteLibrary(of.id);
      back();
      say(`Deleted: ${of.title}`, async () => void (await ipc.restoreLibrary(of.id)));
    });
</script>

{#if page.itemId !== undefined}
  <PageHeader title={item?.title ?? "Saved item"} back={{ name: "Library", go: back }} />
  {#if open.data?.error}
    <p role="alert">This item can't be read. {open.data.error}</p>
  {:else if item}
    {#key item.id}
      <div class="mb-3 flex flex-wrap items-center gap-2">
        <input
          class="min-w-48 flex-1 rounded-lg border border-input bg-card px-3 py-1.5"
          aria-label="Title"
          value={item.title}
          onchange={(e) => rename(item.id, e.currentTarget, item.title)}
          onkeydown={(e) => e.key === "Enter" && e.currentTarget.blur()}
        />
        <Button variant="outline" onclick={() => saveCopy(item.id)}>Save a copy…</Button>
        {#if (item.kind as string) !== "image"}<Button variant="outline" onclick={() => copy(item.kind, item.content)}>Copy</Button>{/if}
        {#if chat(item.chatId)}<Button variant="outline" onclick={() => place.go({ kind: "chat", chatId: item.chatId })}>Open chat</Button>{/if}
        <Button variant="destructive" onclick={() => remove(item)}>Delete</Button>
      </div>
      <p class="mb-3 text-xs text-muted-foreground">
        {item.origin === "app" ? (item.asOf ? `From your data on ${day(item.asOf)}` : "From your data") : "Made by the assistant"}
      </p>
      {#if (item.kind as string) === "image"}
        <img src="data:image/*;base64,{item.content}" alt={item.title} class="max-w-full rounded-lg border" />
      {:else if fits(shown(item.kind, item.content))}
        <Body card={shown(item.kind, item.content)} title={item.title} />
      {:else}
        <p>This item can't be shown.</p>
      {/if}
    {/key}
  {/if}
{:else}
  <PageHeader title="Library">
    <div class="flex flex-wrap gap-2">
      <input type="search" class="min-w-48 flex-1 rounded-lg border border-input bg-card px-3 py-1.5" placeholder="Search" aria-label="Search the Library" bind:value={search} />
      <select class="rounded-lg border border-input bg-card px-2 py-1.5" aria-label="Kind" bind:value={kind}>
        <option value="">All kinds</option>
        {#each Object.entries(KINDS) as [value, [name]] (value)}<option {value}>{name}</option>{/each}
      </select>
    </div>
  </PageHeader>
  <Loaded from={list}>
    {#snippet children(found)}
      {#if found.total === 0}
        {#if search || kind}<p class="text-muted-foreground">Nothing found.</p>
        {:else}<EmptyState icon={LibraryIcon} text="Things you save from chats appear here." />{/if}
      {:else}
        <ul class="divide-y rounded-xl border bg-card">
          {#each found.items as row (row.id)}
            {@const [name, Icon] = about(row.kind)}
            <li>
              <button type="button" class="flex w-full items-center gap-3 px-4 py-3 text-left hover:bg-muted" onclick={() => place.go({ kind: "library", itemId: row.id })}>
                <Icon class="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                <span class="sr-only">{name}:</span>
                <span class="min-w-0 flex-1">
                  <span class="block truncate font-medium">{row.title}</span>
                  {#if chat(row.chatId)}<span class="block truncate text-xs text-muted-foreground">from chat {chat(row.chatId)!.title}</span>{/if}
                </span>
                <span class="shrink-0 text-xs text-muted-foreground">{when(row.updatedAt)}</span>
              </button>
            </li>
          {/each}
        </ul>
        {#if found.total > found.items.length}<Button variant="outline" class="mt-3" onclick={() => (most += 50)}>Show more</Button>{/if}
      {/if}
    {/snippet}
  </Loaded>
{/if}
