<script lang="ts">
  import "../app.css";
  import { untrack } from "svelte";
  import { ModeWatcher } from "mode-watcher";
  import Confirm from "$lib/components/Confirm.svelte";
  import Toast from "$lib/components/Toast.svelte";
  import { live } from "$lib/stores/live.svelte";
  import { savedLook, show } from "$lib/stores/theme.svelte";

  let { children } = $props();

  // If it can't be read, the window follows the Mac, and Settings says why.
  const look = live(savedLook, "settings");
  $effect(() => {
    const now = look.data;
    // `mode-watcher` reads what it writes.
    if (now) untrack(() => show(now));
  });
</script>

<ModeWatcher />
{@render children()}
<Toast />
<Confirm />
