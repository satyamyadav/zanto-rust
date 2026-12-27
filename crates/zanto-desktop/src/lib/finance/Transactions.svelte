<script lang="ts">
  import EmptyState from "$lib/components/EmptyState.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import { Button } from "$lib/components/ui/button";
  import { nav } from "$lib/stores/nav.svelte";
  import List from "@lucide/svelte/icons/list";
</script>

<PageHeader title="Transactions" />
<EmptyState icon={List} text="Every payment from your statements, to search, sort and correct.">
  <Button onclick={() => nav.go({ kind: "import" })}>Import a statement</Button>
</EmptyState>
