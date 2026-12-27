<script lang="ts">
  import * as Dialog from "$lib/components/ui/dialog";
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { question, answer } from "$lib/stores/confirm.svelte";

  const q = $derived(question.pending);
  let typed = $state("");
  let input = $state<HTMLElement | null>(null);
  let cancel = $state<HTMLElement | null>(null);

  function focus(e: Event) {
    e.preventDefault();
    typed = "";
    (input ?? cancel)?.focus();
  }
</script>

<Dialog.Root bind:open={() => !!q, (open) => { if (!open) answer(false); }}>
  {#if q}
    <Dialog.Content class="sm:max-w-md" showCloseButton={false} onOpenAutoFocus={focus}>
      <Dialog.Header>
        <Dialog.Title class="text-base">{q.title}</Dialog.Title>
        {#if q.body}<Dialog.Description>{q.body}</Dialog.Description>{/if}
      </Dialog.Header>
      {#if q.word}
        <label class="grid gap-2">
          <span>Type "{q.word}" to go on</span>
          <Input bind:ref={input} bind:value={typed} autocomplete="off" autocapitalize="off" spellcheck={false} />
        </label>
      {/if}
      <Dialog.Footer>
        <Button bind:ref={cancel} variant="outline" onclick={() => answer(false)}>{q.cancel ?? "Cancel"}</Button>
        <Button
          variant={q.destructive ? "destructive" : "default"}
          disabled={!!q.word && typed.trim() !== q.word}
          onclick={() => answer(true)}
        >
          {q.action}
        </Button>
      </Dialog.Footer>
    </Dialog.Content>
  {/if}
</Dialog.Root>
