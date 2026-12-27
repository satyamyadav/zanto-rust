<script lang="ts">
  import EmptyState from "$lib/components/EmptyState.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import { Button } from "$lib/components/ui/button";
  import { nav } from "$lib/stores/nav.svelte";
  import ChartPie from "@lucide/svelte/icons/chart-pie";
</script>

<PageHeader title="Overview" />
<EmptyState icon={ChartPie} text="Here you see what came in, what went out, and where it went. Import a statement to begin.">
  <Button onclick={() => nav.go({ kind: "import" })}>Import a statement</Button>
</EmptyState>
