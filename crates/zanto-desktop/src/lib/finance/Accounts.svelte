<script lang="ts">
  import EmptyState from "$lib/components/EmptyState.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import Landmark from "@lucide/svelte/icons/landmark";
</script>

<PageHeader title="Accounts" />
<EmptyState icon={Landmark} text="Your bank accounts, cards and cash, with what is in them." />
