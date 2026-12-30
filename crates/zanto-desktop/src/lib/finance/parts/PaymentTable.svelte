<script lang="ts">
  import { amount, day } from "$lib/format";
  import type { Category, Tx } from "$lib/ipc";
  import ArrowLeftRight from "@lucide/svelte/icons/arrow-left-right";
  import FileText from "@lucide/svelte/icons/file-text";
  import Pencil from "@lucide/svelte/icons/pencil";
  import CategorySelect from "./CategorySelect.svelte";

  let { rows, categories, code, selected, closed, onselect, onpick, onopen }: {
    rows: Tx[];
    categories: Category[];
    /** Show the currency of each amount. */
    code: boolean;
    selected: Set<number>;
    /** Another number each time a sheet has closed. */
    closed: number;
    /** Missing while these are not the rows of the present filter. */
    onselect?: (ids: Set<number>) => void;
    onpick: (t: Tx, category: string | null) => Promise<boolean>;
    onopen: (t: Tx) => void;
  } = $props();

  const days = $derived.by(() => {
    const out: { date: string; rows: Tx[] }[] = [];
    for (const t of rows) {
      if (out.at(-1)?.date === t.date) out.at(-1)!.rows.push(t);
      else out.push({ date: t.date, rows: [t] });
    }
    return out;
  });
  const all = $derived(rows.length > 0 && rows.every((r) => selected.has(r.id)));

  /** The ones on this page. Those on other pages stay as they are. */
  function toggleAll() {
    const next = new Set(selected);
    for (const { id } of rows) all ? next.delete(id) : next.add(id);
    onselect?.(next);
  }
  function toggle(id: number) {
    const next = new Set(selected);
    if (!next.delete(id)) next.add(id);
    onselect?.(next);
  }

  // After a change the row can be on another day, or no longer fit the filter. Then it is a new
  // element, or gone, and the focus with it: it goes to the row if it is in view, or to the one now in its place.
  let box = $state<HTMLElement>();
  let used: { id: number; at: number } | null = null;
  function use<T>(t: Tx, run: (t: Tx) => T): T {
    used = { id: t.id, at: rows.indexOf(t) };
    return run(t);
  }
  $effect(() => {
    rows;
    closed;
    // The closing sheet first tries to give the focus back itself.
    const timer = setTimeout(() => {
      // In WebKit a click on a button gives the focus to the box around it. And a button that just
      // became disabled keeps it until the window is drawn again, which can be later than this.
      const now = document.activeElement;
      if (now !== document.body && now !== box && !now?.matches(":disabled")) return;
      // The button to the next page can't be pressed on the last one. In the list, the keys scroll it.
      if (!used) return box?.focus({ preventScroll: true });
      const names = box!.querySelectorAll<HTMLElement>("[data-name]");
      const row = names[rows.findIndex((r) => r.id === used!.id)];
      const [area, at] = [box!.getBoundingClientRect(), row?.getBoundingClientRect()];
      const seen = at && at.bottom > area.top && at.top < area.bottom;
      (seen ? row : names[Math.min(used.at, rows.length - 1)])?.focus({ preventScroll: true });
    }, 50);
    return () => clearTimeout(timer);
  });

  // The rows are a grid, so that the same cells fit 360 px and 1,100 px. The roles keep it a table.
  const grid =
    "grid items-center gap-x-3 px-3 grid-cols-[1.25rem_minmax(0,1fr)_auto] @lg:grid-cols-[1.25rem_minmax(0,1fr)_8.5rem_9.5rem] @2xl:grid-cols-[1.25rem_minmax(0,1fr)_10rem_8rem_9.5rem]";
</script>

{#snippet sign(Icon: typeof Pencil, text: string)}
  <span title={text} class="shrink-0 text-muted-foreground"><Icon class="size-3" /><span class="sr-only">{text}</span></span>
{/snippet}

<!-- Only the rows scroll. `relative`: for what is hidden but read aloud. -->
<div bind:this={box} data-fill tabindex="-1" class="relative min-h-0 scroll-pt-18 overflow-x-hidden overflow-y-auto rounded-xl border bg-card outline-none dark:scheme-dark">
  <!-- svelte-ignore a11y_no_redundant_roles -->
  <table role="table" aria-label="Payments" class="block">
    <thead role="rowgroup" class="sticky top-0 z-10 block border-b bg-card text-xs text-muted-foreground">
      <tr role="row" class="{grid} h-9">
        <th role="columnheader" class="flex">
          <input type="checkbox" class="size-4 accent-primary" aria-label="Select all shown" checked={all} disabled={!onselect} onchange={toggleAll} />
        </th>
        <th role="columnheader" class="text-left font-medium">Name</th>
        <th role="columnheader" class="sr-only text-left font-medium @lg:not-sr-only @lg:pl-2">Category</th>
        <th role="columnheader" class="sr-only text-left font-medium @2xl:not-sr-only">Account</th>
        <th role="columnheader" class="text-right font-medium">Amount</th>
      </tr>
    </thead>
    {#each days as group (group.date)}
      <tbody role="rowgroup" class="block">
        <!-- Only here stands the date: it stays until its payments are gone. -->
        <tr role="row" class="sticky top-9 z-[5] block border-b bg-muted">
          <th role="rowheader" class="block px-3 py-1.5 text-left text-xs font-medium text-muted-foreground">{day(group.date)}</th>
        </tr>
        {#each group.rows as t (t.id)}
          {@const isIn = t.direction === "in"}
          <!-- The name is the button; a click anywhere else in the row is a shortcut for the mouse. -->
          <!-- svelte-ignore a11y_click_events_have_key_events -->
          <tr
            role="row"
            class={[grid, "cursor-pointer border-b py-2 hover:bg-muted/50 @lg:min-h-11 @lg:py-1.5", selected.has(t.id) && "bg-accent/50"]}
            onclick={(e) => { if (!(e.target as Element).closest("input, select, button, label")) use(t, onopen); }}
          >
            <td role="cell" class="row-span-2 flex self-start pt-0.5 @lg:row-span-1 @lg:self-center @lg:pt-0">
              <input type="checkbox" class="size-4 accent-primary" aria-label="Select {t.name}, {day(t.date)}" checked={selected.has(t.id)} disabled={!onselect} onchange={() => toggle(t.id)} />
            </td>
            <td role="cell" class="min-w-0">
              <div class="flex items-center gap-1.5">
                <button type="button" data-name class="truncate rounded-sm text-left outline-none focus-visible:ring-2 focus-visible:ring-ring" title={t.name} onclick={() => use(t, onopen)}>{t.name}</button>
                {#if t.source === "import"}{@render sign(FileText, "Imported")}{/if}
                {#if t.edited}{@render sign(Pencil, "Changed by you")}{/if}
              </div>
              <div class="flex gap-1.5 text-xs text-muted-foreground">
                <span class="hidden truncate @lg:block @2xl:hidden">{t.account}</span>
                {#if t.note}<span class="truncate" title={t.note}>{t.note}</span>{/if}
              </div>
            </td>
            <td role="cell" class="order-1 flex min-w-0 items-center gap-2 @lg:order-none">
              {#if t.kind === "transfer"}
                <span class="flex min-w-0 items-center gap-1.5 text-muted-foreground @lg:pl-2">
                  <ArrowLeftRight class="size-3.5 shrink-0" />
                  <span class="truncate" title={t.transfer?.otherAccount}>{t.transfer ? `${isIn ? "From" : "To"} ${t.transfer.otherAccount}` : "Transfer"}</span>
                </span>
              {:else if t.excluded}
                <span class="rounded-md bg-muted whitespace-nowrap px-2 py-0.5 text-xs text-muted-foreground">Not counted</span>
              {:else if t.kind === "payment" && !t.category}
                <span class="text-muted-foreground @lg:pl-2">Card payment</span>
              {:else}
                <CategorySelect quiet label="Category of {t.name}" value={t.category} {categories} onpick={(c) => use(t, () => onpick(t, c))} class="-ml-2 max-w-36 @lg:ml-0 @lg:max-w-none" />
              {/if}
            </td>
            <td role="cell" class="order-1 max-w-28 truncate text-right text-xs text-muted-foreground @lg:sr-only @lg:order-none @2xl:not-sr-only @2xl:max-w-none @2xl:truncate @2xl:text-left" title={t.account}>{t.account}</td>
            <td role="cell" class={["self-start text-right whitespace-nowrap tabular-nums @lg:self-center", t.excluded || t.kind === "transfer" ? "text-muted-foreground" : isIn && "text-success-soft-foreground"]}>
              {amount(isIn ? t.amount : -t.amount, t.currency, { plus: true, code })}
            </td>
          </tr>
        {/each}
      </tbody>
    {/each}
  </table>
</div>
