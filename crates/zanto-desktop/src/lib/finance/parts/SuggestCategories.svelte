<script lang="ts">
  // "Sort by shop" with the assistant: it fills the table, "Apply" does it, one Undo takes it back.
  import { Button } from "$lib/components/ui/button";
  import { ipc, type Category, type Shop } from "$lib/ipc";
  import { assistant, providerName } from "$lib/stores/assistant.svelte";
  import { confirm } from "$lib/stores/confirm.svelte";
  import { say } from "$lib/stores/toast.svelte";
  import { undo } from "./act";
  import { some } from "./words";

  let { shops, categories, picks = $bindable() }: { shops: Shop[]; categories: Category[]; picks: Record<string, string> } = $props();

  const chosen = $derived(shops.filter((s) => picks[s.shop]));
  let busy = $state<"asking" | "applying" | null>(null);
  let none = $state(false);

  /** An online service gets nothing before the user's yes. */
  async function allowed() {
    const { provider } = assistant;
    const settings = await ipc.getSettings();
    if (!provider || !settings.providers[provider].online || settings.financeConsent.includes(provider)) return true;
    const name = providerName(provider);
    const yes = await confirm({
      title: `Send finance data to ${name}?`,
      body: "For suggestions it gets the shop names and your category list: no amounts, dates or accounts. Allowing also lets the assistant send finance data when a question needs it. You can change this in Settings > Assistant.",
      action: `Allow for ${name}`,
      cancel: "Don't allow",
    });
    if (yes) await ipc.setProviderOptions(provider, { financeConsent: true });
    return yes;
  }

  async function suggest() {
    busy = "asking";
    none = false;
    try {
      if (await allowed()) {
        const answer = await ipc.suggestCategories();
        const known = new Set(categories.map((c) => c.name));
        picks = Object.fromEntries(answer.filter((a) => known.has(a.category)).map((a) => [a.shop, a.category]));
        none = !shops.some((s) => picks[s.shop]);
      }
    } catch (e) {
      say(String(e));
    }
    busy = null;
  }

  async function apply() {
    busy = "applying";
    const changes: number[] = [];
    let done = 0;
    let wider = 0;
    let failed = "";
    const rule = async (contains: string, category: string, alsoOlder: boolean) => {
      const answer = await ipc.financeAction("save_rule", { contains, category, alsoOlder });
      if (answer.change !== null) changes.push(answer.change);
      return answer;
    };
    try {
      for (const s of $state.snapshot(chosen)) {
        const category = picks[s.shop];
        const first = await rule(s.shop, category, false);
        // The name is also part of other shops' names: that needs its own question, in its row.
        if (first.older > s.count) {
          if (first.change !== null) await ipc.financeAction("undo", { ids: [changes.pop()!] });
          wider++;
        } else {
          await rule(s.shop, category, true);
          done++;
        }
        delete picks[s.shop];
      }
    } catch (e) {
      failed = String(e);
    }
    const left = wider ? ` ${some(wider, "shop")} left: choose ${wider === 1 ? "it" : "them"} in the list.` : "";
    say(failed || `Sorted ${some(done, "shop")}.${left}`, changes.length ? () => undo([...changes]) : undefined);
    busy = null;
  }
</script>

<div class="mb-3 flex flex-wrap items-center gap-2">
  {#if chosen.length}
    <Button onclick={apply} disabled={!!busy}>Apply {chosen.length}</Button>
    <Button variant="ghost" onclick={() => (picks = {})} disabled={!!busy}>Discard</Button>
    <span class="text-muted-foreground">Suggestions. Nothing is changed yet.</span>
  {:else}
    <Button variant="outline" onclick={suggest} disabled={!!busy}>{busy === "asking" ? "Asking…" : "Suggest categories"}</Button>
    {#if none}<span role="status" class="text-muted-foreground">No suggestions.</span>{/if}
  {/if}
</div>
