<script lang="ts">
  import EmptyState from "$lib/components/EmptyState.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import Target from "@lucide/svelte/icons/target";
</script>

<PageHeader title="Budgets" />
<EmptyState icon={Target} text="Set how much you want to spend on something in a month, or save for a goal." />
