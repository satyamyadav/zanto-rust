<script lang="ts">
  import Sheet from "$lib/components/Sheet.svelte";
  import { Input } from "$lib/components/ui/input";
  import type { Budget, Category } from "$lib/ipc";
  import { clearDraft, draft } from "$lib/stores/drafts.svelte";
  import { act } from "./act";
  import CategorySelect from "./CategorySelect.svelte";
  import Field from "./Field.svelte";
  import { AMOUNT_HINT, amountText, parseAmount } from "./money";

  /** A new budget, perhaps with a suggestion in it. */
  let { categories, currency, category = null, limit }: {
    categories: Category[];
    currency: string;
    category?: string | null;
    limit?: number;
  } = $props();

  let open = $state(true);
  // svelte-ignore state_referenced_locally
  const key = `budget:new:${category ?? ""}`;
  // svelte-ignore state_referenced_locally
  const form = draft(key, { category, limit: limit === undefined ? "" : amountText(limit, currency) });
  const typed = $derived(parseAmount(form.value.limit, currency));

  async function save() {
    const { category } = form.value;
    await act("save_budget", { category: category!, currency, limit: typed! }, `Budget for ${category} saved`);
    clearDraft(key);
  }
</script>

<Sheet bind:open title="Add a budget" changed={form.changed} canSave={!!form.value.category && (typed ?? 0) > 0} saveLabel="Add" onsave={save} ondiscard={() => clearDraft(key)}>
  <div class="space-y-4">
    <Field label="Category">
      <CategorySelect value={form.value.category} none="Choose a category" {categories} onpick={(c) => (form.value.category = c)} />
    </Field>
    <Field label="At most in a month ({currency})" error={form.value.limit.trim() && !typed && AMOUNT_HINT}>
      <Input bind:value={form.value.limit} inputmode="decimal" autocomplete="off" class="text-right tabular-nums" />
    </Field>
  </div>
</Sheet>
