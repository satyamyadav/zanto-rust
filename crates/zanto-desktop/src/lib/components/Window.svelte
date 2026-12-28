<script lang="ts">
  import { untrack } from "svelte";
  import { ipc } from "$lib/ipc";
  import { live } from "$lib/stores/live.svelte";
  import { nav } from "$lib/stores/nav.svelte";
  import { undoLast } from "$lib/stores/toast.svelte";
  import LeftMenu, { MENU } from "./LeftMenu.svelte";
  import ErrorState from "./ErrorState.svelte";
  import Loading from "./Loading.svelte";
  import ScreenQuestion from "$lib/chat/ScreenQuestion.svelte";
  import PageArea from "./PageArea.svelte";
  import SidePanel, { BOTH } from "./SidePanel.svelte";
  import Notice from "$lib/pages/settings/Notice.svelte";
  import Trouble from "$lib/pages/settings/Trouble.svelte";

  // ── Start ──
  const start = live(ipc.startState, "settings");
  let ready = $state(false);
  $effect(() => {
    if (start.data?.state === "ok") untrack(first);
  });
  /** Which page comes first. */
  async function first() {
    if (ready) return;
    // If this fails, the pages say so.
    const accounts = await ipc.financeQuery("accounts").catch(() => null);
    if (accounts?.accounts.length === 0) nav.replace({ kind: "first_start" });
    ready = true;
  }

  // ── Menu ──
  const FOLDED = "zanto-menu-folded";
  let folded = $state(localStorage.getItem(FOLDED) === "1");
  function fold() {
    folded = !folded;
    localStorage.setItem(FOLDED, folded ? "1" : "0");
  }

  // ── Beside a chat ──
  let room = $state(0);
  const covers = $derived(room < BOTH);

  // ── Keys ──
  const mac = /Mac/.test(navigator.platform);
  function onkeydown(e: KeyboardEvent) {
    // Not ⌃⌘F: full screen.
    const command = mac ? e.metaKey && !e.ctrlKey : e.ctrlKey;
    if (!command || e.shiftKey || e.altKey || !ready) return;
    // A dialog has to be answered first.
    if (document.querySelector("[role=dialog]")) return;
    const typing = (e.target as Element).closest?.("input:not([type=checkbox], [type=radio]), textarea, [contenteditable]");
    // On the page the user is in, else on the first that has one.
    const inside = document.activeElement?.closest("aside") ?? document;
    const search = inside.querySelector<HTMLInputElement>("[data-area] input[type=search]");
    const page = MENU[Number(e.key) - 1];
    if (page) nav.go({ kind: page.kind });
    else if (e.key === ",") nav.go({ kind: "settings" });
    else if (e.key === "b") fold();
    else if (e.key === "[") nav.back();
    else if (e.key === "]") nav.forward();
    else if (e.key === "f" && search) {
      // In a low window it is scrolled away.
      search.closest("[data-area]")!.scrollTop = 0;
      search.select();
    }
    else if (e.key === "z" && !typing) undoLast();
    else return;
    e.preventDefault();
  }
</script>

<svelte:window {onkeydown} />
<ScreenQuestion />

<div class="flex h-screen bg-background text-sm text-foreground">
  {#if ready && start.data}
    <LeftMenu {folded} attention={start.data.settings !== "ok"} onfold={fold} />
    <div class="relative flex min-w-0 flex-1" bind:clientWidth={room}>
      <div class="flex min-w-0 flex-1" inert={!!nav.side && covers}>
        <PageArea place={nav}>
          {#snippet above()}<div class="*:first:mt-6"><Notice start={start.data!} /></div>{/snippet}
        </PageArea>
      </div>
      {#if nav.side}<SidePanel side={nav.side} {room} {covers} />{/if}
    </div>
  {:else}
    <main class="m-auto w-full max-w-lg p-6">
      {#if start.error}
        <ErrorState text={start.error} onretry={start.reload} />
      {:else if start.data && start.data.state !== "ok"}
        <Trouble start={start.data} onretry={start.reload} />
      {:else}
        <Loading />
      {/if}
    </main>
  {/if}
</div>
