<script lang="ts">
  import Sheet from "$lib/components/Sheet.svelte";
  import { Button } from "$lib/components/ui/button";

  /** After a transfer to or from a deposit or investment: its balance only changes when it is typed. */
  let { name, out, ontype, onclosed }: { name: string; out: boolean; ontype: () => void; onclosed: () => void } = $props();

  let open = $state(true);
  $effect(() => {
    if (!open) onclosed();
  });
</script>

<Sheet bind:open title="One more step">
  <div class="space-y-3 break-words">
    <p class="font-medium">Now type the new balance of {name}.</p>
    <p>
      zanto doesn't change it by itself.
      {out ? "Until that balance includes this money, your total is too low." : "Until this money is taken off that balance, your total is too high."}
    </p>
  </div>
  {#snippet more()}
    <Button variant="ghost" class="ml-auto" onclick={() => (open = false)}>Later</Button>
    <Button onclick={ontype}>Type the balance</Button>
  {/snippet}
</Sheet>
