<script lang="ts">
  import "../app.css";
  import { onMount } from "svelte";
  import { ModeWatcher } from "mode-watcher";
  import Confirm from "$lib/components/Confirm.svelte";
  import Toast from "$lib/components/Toast.svelte";
  import { bootstrapDensity } from "$lib/stores/theme.svelte";

  let { children } = $props();

  onMount(() => bootstrapDensity());
</script>

<ModeWatcher />
{@render children()}
<Toast />
<Confirm />
