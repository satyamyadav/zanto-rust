<script lang="ts">
  // A placeholder: package 3c fills it.
  import EmptyState from "$lib/components/EmptyState.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import LibraryIcon from "@lucide/svelte/icons/library";
</script>

<PageHeader title="Library" />
<EmptyState icon={LibraryIcon} text="Things you save from chats appear here." />
