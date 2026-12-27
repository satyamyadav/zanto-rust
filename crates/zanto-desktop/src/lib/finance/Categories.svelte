<script lang="ts">
  import EmptyState from "$lib/components/EmptyState.svelte";
  import Loaded from "$lib/components/Loaded.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import Sheet from "$lib/components/Sheet.svelte";
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { ipc, type Category, type Rule } from "$lib/ipc";
  import { confirm } from "$lib/stores/confirm.svelte";
  import { clearDraft, Draft, draft } from "$lib/stores/drafts.svelte";
  import { live } from "$lib/stores/live.svelte";
  import { nav, type Page } from "$lib/stores/nav.svelte";
  import ArrowLeft from "@lucide/svelte/icons/arrow-left";
  import CircleCheck from "@lucide/svelte/icons/circle-check";
  import Tags from "@lucide/svelte/icons/tags";
  import { act, makeRule, tryAct } from "./parts/act";
  import Block from "./parts/Block.svelte";
  import CategorySelect from "./parts/CategorySelect.svelte";
  import Field from "./parts/Field.svelte";
  import More from "./parts/More.svelte";
  import PageMenu from "./parts/PageMenu.svelte";
  import Rows from "./parts/Rows.svelte";
  import Select from "./parts/Select.svelte";
  import ShopTable from "./parts/ShopTable.svelte";
  import { steady } from "./parts/steady";
  import { some } from "./parts/words";

  let { page }: { page: Extract<Page, { kind: "categories" }> } = $props();
  const sorting = $derived(page.section === "shops");

  const data = live(async () => {
    const [{ categories }, { rules, shops }, { totals }] = await Promise.all([ipc.financeQuery("categories"), ipc.financeQuery("rules"), ipc.financeQuery("accounts")]);
    return { categories, rules, shops, code: totals.length > 1 };
  }, "finance");
  const GROUPS = [["Spending", "expense"], ["Income", "income"]] as const;

  // ── One sheet for four small forms ──
  type Form = { name: string; type: Category["type"]; into: number | null; contains: string; category: string | null };
  type Open = { kind: "category" | "merge" | "rule"; title: string; id?: number; label: string };
  let sheet = $state.raw<(Open & { key: string; form: Draft<Form> }) | null>(null);
  let open = $state(false);
  function edit(what: Open, from: Partial<Form>) {
    const key = `${what.kind}:${what.id ?? "new"}`;
    sheet = { ...what, key, form: draft<Form>(key, { name: "", type: "expense", into: null, contains: "", category: null, ...from }) };
    open = true;
  }
  const categories = $derived(data.data?.categories ?? []);
  const from = $derived(sheet?.kind === "merge" ? categories.find((c) => c.id === sheet!.id) : undefined);
  const canSave = $derived.by(() => {
    if (!sheet) return false;
    const f = sheet.form.value;
    return sheet.kind === "category" ? !!f.name.trim() : sheet.kind === "merge" ? f.into !== null : !!f.contains.trim() && !!f.category;
  });
  async function save() {
    const { kind, id, key, form } = sheet!;
    const f = $state.snapshot(form.value) as Form;
    const name = f.name.trim();
    if (kind === "category") {
      await act("save_category", id === undefined ? { name, type: f.type } : { id, name }, id === undefined ? `Added ${name}` : `Renamed to ${name}`);
    } else if (kind === "merge") {
      const into = categories.find((c) => c.id === f.into)!;
      const yes = await confirm({
        title: `Merge ${from!.name} into ${into.name}?`,
        body: `${some(from!.count, "payment")} and ${some(from!.rules, "rule")} move to ${into.name}.${from!.budgets ? ` The budget of ${from!.name} goes away${into.budgets ? `, the one of ${into.name} stays` : ""}.` : ""}`,
        action: "Merge",
      });
      // Nothing went wrong, but the sheet stays.
      if (!yes) throw "";
      await act("merge_category", { id: id!, intoId: into.id }, `Merged ${from!.name} into ${into.name}`);
    } else if (id === undefined) {
      if (!(await makeRule({ contains: f.contains.trim(), category: f.category!, name: `"${f.contains.trim()}"` }))) throw "The rule was not saved.";
    } else {
      const { older } = await act("save_rule", { id, contains: f.contains, category: f.category!, alsoOlder: false }, "Changed the rule");
      if (older) await makeRule({ contains: f.contains.trim(), category: f.category!, name: `"${f.contains.trim()}"` });
    }
    clearDraft(key);
  }

  async function remove(c: Category) {
    const also = [c.budgets && "its budget", c.rules && some(c.rules, "rule")].filter(Boolean).join(" and ");
    const yes = await confirm({
      title: `Delete ${c.name}?`,
      body: `${c.count ? `${some(c.count, "payment")} will have no category. The payments themselves stay.` : "No payment uses it."}${also ? ` It also deletes ${also}.` : ""}`,
      action: `Delete ${c.name}`,
      destructive: true,
    });
    if (yes) await tryAct("delete_category", { id: c.id }, `Deleted ${c.name}`);
  }
</script>

{#if sorting}
  <Button variant="ghost" size="sm" class="mb-2 -ml-2" onclick={() => nav.go({ kind: "categories" })}><ArrowLeft /> Categories and rules</Button>
{/if}
<PageHeader title={sorting ? "Sort by shop" : "Categories and rules"}>
  {#snippet action()}
    <div class="flex items-center gap-2">
      {#if !sorting}<Button onclick={() => edit({ kind: "category", title: "Add a category", label: "Add" }, {})}>Add a category</Button>{/if}
      <PageMenu />
    </div>
  {/snippet}
</PageHeader>

<Loaded from={data}>
  {#snippet loading()}<Rows />{/snippet}
  {#snippet children({ categories, rules, shops, code })}
    {#if sorting}
      {#if shops.length}
        <p class="mb-4 max-w-2xl text-muted-foreground">Choose a category for each shop. It counts for all its payments, and zanto remembers it for the next ones. The largest come first.</p>
        <ShopTable {shops} {categories} {code} />
      {:else}
        <EmptyState icon={CircleCheck} text="Every payment has a category.">
          <Button onclick={() => nav.go({ kind: "overview" })}>See where the money went</Button>
        </EmptyState>
      {/if}
    {:else}
      <div class="space-y-6">
        {#if shops.length}
          <div class="flex flex-wrap items-center gap-3 rounded-xl border bg-card px-4 py-3">
            <span class="min-w-40 flex-1">{some(shops.length, "shop")} without a category. Sort them once, and zanto remembers.</span>
            <Button variant="outline" onclick={() => nav.go({ kind: "categories", section: "shops" })}>Sort by shop</Button>
          </div>
        {/if}

        <div class="grid items-start gap-4 @2xl:grid-cols-2">
          {#each GROUPS as [title, type] (type)}
            <Block {title}>
              <ul use:steady class="-my-1 divide-y">
                {#each categories.filter((c) => c.type === type) as c (c.id)}
                  <li class="flex items-center gap-2 py-1">
                    <span class="min-w-0 flex-1 truncate" title={c.name}>{c.name}</span>
                    {#if c.count}
                      <Button variant="ghost" size="sm" class="font-normal text-muted-foreground" aria-label="{some(c.count, 'payment')} in {c.name}" onclick={() => nav.go({ kind: "transactions", filter: { categories: [c.name] } })}>{some(c.count, "payment")}</Button>
                    {/if}
                    <More
                      small
                      label="More for {c.name}"
                      items={[
                        { label: "Rename…", onselect: () => edit({ kind: "category", id: c.id, title: "Rename a category", label: "Save" }, { name: c.name, type: c.type }) },
                        ...(categories.some((x) => x.type === c.type && x.id !== c.id) ? [{ label: "Merge into another…", onselect: () => edit({ kind: "merge", id: c.id, title: `Merge ${c.name}`, label: "Merge" }, {}) }] : []),
                        { label: "Delete…", destructive: true, onselect: () => remove(c) },
                      ]}
                    />
                  </li>
                {:else}
                  <li class="py-1 text-muted-foreground">None yet.</li>
                {/each}
              </ul>
            </Block>
          {/each}
        </div>

        <Block title="Rules">
          {#snippet action()}<Button variant="outline" size="sm" onclick={() => edit({ kind: "rule", title: "Add a rule", label: "Add" }, {})}>Add a rule</Button>{/snippet}
          <p class="mb-3 text-muted-foreground">A rule gives new payments their category. If two fit, the longer text wins. What you sorted yourself is never changed.</p>
          {#if rules.length}
            <ul use:steady class="-mb-1 divide-y border-t">
              {#each rules as r (r.id)}
                <li class="flex items-center gap-2 py-1">
                  <span class="min-w-0 flex-1 break-words">Name contains "{r.contains}" → <span class="font-medium">{r.category}</span></span>
                  <Button variant="ghost" size="sm" class="font-normal text-muted-foreground" aria-label="{some(r.count, 'payment')} with {r.contains}" onclick={() => nav.go({ kind: "transactions", filter: { text: r.contains } })}>{some(r.count, "payment")}</Button>
                  <More
                    small
                    label="More for {r.contains}"
                    items={[
                      { label: "Change…", onselect: () => edit({ kind: "rule", id: r.id, title: "Change a rule", label: "Save" }, { contains: r.contains, category: r.category }) },
                      { label: "Delete rule", destructive: true, onselect: () => tryAct("delete_rule", { id: r.id }, `Deleted the rule for "${r.contains}"`) },
                    ]}
                  />
                </li>
              {/each}
            </ul>
          {:else}
            <div class="flex items-center gap-3 rounded-lg bg-muted px-3 py-2"><Tags class="size-4 shrink-0" /> No rules yet. "Sort by shop" makes them for you.</div>
          {/if}
        </Block>
      </div>
    {/if}
  {/snippet}
</Loaded>

{#if sheet}
  {@const { form, kind, id, key } = sheet}
  <Sheet bind:open title={sheet.title} changed={form.changed} {canSave} saveLabel={sheet.label} onsave={save} ondiscard={() => clearDraft(key)}>
    <div class="space-y-4">
      {#if kind === "category"}
        <Field label="Name"><Input bind:value={form.value.name} autocomplete="off" maxlength={60} /></Field>
        {#if id === undefined}
          <Field label="Kind" hint="This can't change later.">
            <Select bind:value={form.value.type}><option value="expense">Spending</option><option value="income">Income</option></Select>
          </Field>
        {/if}
      {:else if kind === "merge" && from}
        <Field label="Put everything from {from.name} into" hint="Only categories of the same kind can be merged.">
          <Select bind:value={form.value.into}>
            <option value={null} disabled>Choose a category</option>
            {#each categories.filter((c) => c.type === from.type && c.id !== from.id) as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
          </Select>
        </Field>
      {:else if kind === "rule"}
        <Field label="Name contains" hint="A part of the name is enough, for example the shop without its number."><Input bind:value={form.value.contains} autocomplete="off" /></Field>
        <Field label="Category"><CategorySelect value={form.value.category} none="Choose a category" {categories} onpick={(c) => (form.value.category = c)} /></Field>
      {/if}
    </div>
  </Sheet>
{/if}
