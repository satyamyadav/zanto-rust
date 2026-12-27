<script lang="ts">
  import EmptyState from "$lib/components/EmptyState.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import FileDown from "@lucide/svelte/icons/file-down";
</script>

<PageHeader title="Import" />
<EmptyState
  icon={FileDown}
  text="Download a statement from your bank's website as PDF, CSV or Excel and drop it here."
/>
