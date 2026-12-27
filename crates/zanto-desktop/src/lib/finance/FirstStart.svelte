<script lang="ts">
  import EmptyState from "$lib/components/EmptyState.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import { Button } from "$lib/components/ui/button";
  import { nav } from "$lib/stores/nav.svelte";
  import Wallet from "@lucide/svelte/icons/wallet";
</script>

<PageHeader title="Welcome to zanto" />
<EmptyState
  icon={Wallet}
  text="See where your money goes, from your own bank and card statements. Everything stays on this Mac."
>
  <div class="flex gap-2">
    <Button onclick={() => nav.go({ kind: "import" })}>Import a statement</Button>
    <Button variant="ghost" onclick={() => nav.go({ kind: "overview" })}>Skip</Button>
  </div>
</EmptyState>
