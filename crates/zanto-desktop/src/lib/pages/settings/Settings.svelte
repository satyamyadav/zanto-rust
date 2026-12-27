<script lang="ts">
  import EmptyState from "$lib/components/EmptyState.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import SettingsIcon from "@lucide/svelte/icons/settings";
</script>

<PageHeader title="Settings" />
<EmptyState icon={SettingsIcon} text="Look, money, your data and backups, and about zanto." />
