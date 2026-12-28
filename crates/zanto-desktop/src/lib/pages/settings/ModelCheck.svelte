<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import { ipc, type ModelTest, type Provider } from "$lib/ipc";
  import { announce } from "$lib/stores/toast.svelte";
  import Check from "@lucide/svelte/icons/check";
  import X from "@lucide/svelte/icons/x";
  import LoaderCircle from "@lucide/svelte/icons/loader-circle";
  import { accountPage, problemText } from "./assistant";

  /** Tests the model at once. `key`, `address`: typed, not saved yet. */
  let { provider, model, key = null, address = null, result = $bindable() }: { provider: Provider; model: string; key?: string | null; address?: string | null; result?: ModelTest } = $props();

  let error = $state<string | null>(null);
  let running = $state(false);
  async function run() {
    running = true;
    error = null;
    result = undefined;
    try {
      result = await ipc.testModel(provider, model, key, address);
      announce(result.ok ? "The test passed" : "The test failed");
    } catch (e) {
      error = String(e);
    }
    running = false;
  }
  run();

  /** These say that the service was reached. */
  const reached = $derived(result && (result.ok || ["empty", "refused", "no_credit", "busy", "too_long", "no_model"].includes(result.problem?.code ?? "")));
  const lines = $derived<[string, boolean | null][]>([
    ["Connected", result ? !!reached : null],
    ["Answers", result ? result.ok : null],
    ["Can use tools", result ? !!result.tools : null],
  ]);
</script>

<div class="space-y-2">
  <ul class="space-y-1">
    {#each lines as [name, ok] (name)}
      <li class="flex items-center gap-2">
        {#if ok === null}<LoaderCircle class="size-4 text-muted-foreground {running ? 'animate-spin' : ''}" />
        {:else if ok}<Check class="size-4 text-success" />
        {:else}<X class="size-4 text-destructive" />{/if}
        <span>{name}<span class="sr-only">: {ok === null ? "not known yet" : ok ? "yes" : "no"}</span></span>
      </li>
    {/each}
  </ul>
  {#if result?.ok && !result.tools}<p>This model can chat, but can't use your finance data.</p>{/if}
  {#if result?.problem && !result.ok}
    <div role="alert" class="space-y-1 text-destructive-soft-foreground">
      <p>{problemText(result.problem, model)}</p>
      {#if result.problem.detail}<details class="text-muted-foreground"><summary>Details</summary>{result.problem.detail}</details>{/if}
    </div>
    <div class="flex gap-2">
      <Button variant="outline" onclick={run}>Try again</Button>
      {#if result.problem.code === "no_credit" && accountPage(provider)}
        <Button variant="outline" onclick={() => ipc.openUrl(accountPage(provider)!)}>Open account page</Button>
      {/if}
    </div>
  {/if}
  {#if error}<p role="alert" class="text-destructive-soft-foreground">{error}</p>{/if}
</div>
