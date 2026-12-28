<script lang="ts">
  // A placeholder: package 3b fills it.
  import EmptyState from "$lib/components/EmptyState.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import Sparkles from "@lucide/svelte/icons/sparkles";
</script>

<PageHeader title="Turn on the assistant" />
<EmptyState icon={Sparkles} text="This isn't ready yet. Here you will choose where the assistant runs: on this Mac, or online." />
