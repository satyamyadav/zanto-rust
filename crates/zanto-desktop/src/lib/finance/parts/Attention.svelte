<script lang="ts">
  import Sheet from "$lib/components/Sheet.svelte";
  import { Button } from "$lib/components/ui/button";
  import Line from "./Line.svelte";
  import { steady } from "./steady";
  import type { Todo } from "./todos";

  /** One line for everything that needs the user. It opens the list; a single thing is the line itself. */
  let { label, text, todos }: { label: string; text: (count: number) => string; todos: Todo[] } = $props();

  let open = $state(false);
  function go(todo: Todo) {
    open = false;
    todo.go();
  }
</script>

{#snippet line(todo: Todo)}
  <Line warn={todo.warn}>
    {todo.text}
    {#snippet actions()}
      <Button variant="outline" size="sm" onclick={() => go(todo)}>{todo.button}</Button>
      {#if todo.other}<Button variant="ghost" size="sm" onclick={todo.other.run}>{todo.other.name}</Button>{/if}
    {/snippet}
  </Line>
{/snippet}

{#if todos.length}
  <div use:steady role="group" aria-label={label}>
    {#if todos.length === 1}
      {@render line(todos[0])}
    {:else}
      <Line warn={todos.some((t) => t.warn)}>
        <span class="font-medium">{text(todos.length)}</span>
        {#snippet actions()}<Button variant="outline" size="sm" onclick={() => (open = true)}>Show</Button>{/snippet}
      </Line>
    {/if}
  </div>
{/if}

<Sheet bind:open title={label}>
  {#if todos.length}
    <ul use:steady class="space-y-3">
      {#each todos as todo (todo.key)}<li>{@render line(todo)}</li>{/each}
    </ul>
  {:else}
    <p class="text-muted-foreground">Nothing is left here.</p>
  {/if}
</Sheet>
