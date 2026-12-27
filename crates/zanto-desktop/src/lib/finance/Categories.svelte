<script lang="ts">
  import EmptyState from "$lib/components/EmptyState.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import Tags from "@lucide/svelte/icons/tags";
</script>

<PageHeader title="Categories and rules" />
<EmptyState icon={Tags} text="Sort your payments: groceries, rent, fun. A rule does it for you next time." />
