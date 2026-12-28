<script lang="ts">
  // A question caused by a screen, not by a chat (`chatId: null`): shown wherever the user is.
  import { askFor } from "$lib/stores/chat.svelte";
  import Question from "./Question.svelte";

  const ask = $derived(askFor(null));
</script>

{#if ask}
  <!-- Over an open sheet too, which turns clicks off outside itself. -->
  <div class="pointer-events-auto fixed inset-x-0 bottom-4 z-[60] mx-auto max-h-[60vh] max-w-[760px] overflow-y-auto px-4 text-sm text-foreground">
    {#key ask.id}<Question {ask} over />{/key}
  </div>
{/if}
