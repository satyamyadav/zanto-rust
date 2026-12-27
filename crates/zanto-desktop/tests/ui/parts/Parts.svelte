<script lang="ts">
  // The shared parts on one page, for `parts.spec.ts`. Not in the app.
  import Confirm from "$lib/components/Confirm.svelte";
  import Loaded from "$lib/components/Loaded.svelte";
  import Sheet from "$lib/components/Sheet.svelte";
  import Toast from "$lib/components/Toast.svelte";
  import { confirm } from "$lib/stores/confirm.svelte";
  import { clearDraft, draft } from "$lib/stores/drafts.svelte";
  import { live } from "$lib/stores/live.svelte";
  import { say, undoLast } from "$lib/stores/toast.svelte";
  import { ipc } from "$lib/ipc";

  const test = window as any;
  let saved = $state({ name: "Everyday" });
  let open = $state(false);
  let form = $state.raw(draft("account:1", { name: "Everyday" }));
  let answer = $state("");
  let undone = $state(0);
  const data = live(() => test.load() as Promise<string>, "finance");
  let saves = 0;
  test.look = () => ipc.setLook({ hideAmounts: true });
  test.change = () => ipc.financeAction("save_rate", { from: "EUR", rate: 1 });

  function edit() {
    form = draft("account:1", saved);
    open = true;
  }
  async function ask(word?: string) {
    answer = String(await confirm({ title: "Delete 12 transactions?", action: "Delete 12 transactions", destructive: true, word }));
  }
</script>

<main>
  <button onclick={edit}>Edit</button>
  <button onclick={() => (open = false)}>Go away</button>
  <button onclick={() => (saved = { name: "Changed elsewhere" })}>Change elsewhere</button>
  <button onclick={() => ask()}>Ask</button>
  <button onclick={() => ask("delete")}>Ask for a word</button>
  <button onclick={() => say("Deleted 1 payment", async () => void (undone += 1))}>Delete</button>
  <button onclick={() => say("Deleted 2 payments", async () => { throw "That was changed since."; })}>Delete badly</button>
  <button onclick={() => say("Deleted 3 payments", async () => false)}>Delete and refuse</button>
  <button onclick={undoLast}>Undo from outside</button>
  <p>saved: {saved.name}, answer: {answer}, undone: {undone}</p>
  <Loaded from={data}>{#snippet children(text)}<p>data: {text}</p>{/snippet}</Loaded>
</main>

<Sheet
  bind:open
  title="Account"
  changed={form.changed}
  canSave={form.value.name !== ""}
  onsave={async () => {
    test.saves = ++saves;
    await new Promise((r) => setTimeout(r, 100));
    if (form.value.name === "Taken") throw "This name already exists.";
    saved = { ...form.value };
    clearDraft("account:1");
  }}
  ondiscard={() => clearDraft("account:1")}
>
  <label>Name <input bind:value={form.value.name} /></label>
  {#if form.isOld(saved)}<p>This was changed meanwhile.</p>{/if}
</Sheet>
<Toast />
<Confirm />
