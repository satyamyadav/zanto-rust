<script lang="ts">
  import type { Category } from "$lib/ipc";
  import { cn } from "$lib/utils";
  import Select from "./Select.svelte";
  import { NO_CATEGORY } from "./words";

  let { value, categories, label, none = NO_CATEGORY, quiet = false, onpick, class: className, ...rest }: {
    value: string | null;
    categories: Category[];
    label?: string;
    /** What stands for "without a category". */
    none?: string;
    /** In a list: looks like text until the mouse or the focus is on it. */
    quiet?: boolean;
    /** Answers false if nothing changed: then the old one is shown again. */
    onpick: (category: string | null) => unknown;
    class?: string;
    id?: string;
    disabled?: boolean;
  } = $props();

  const types = $derived([
    ["Spending", categories.filter((c) => c.type === "expense")],
    ["Income", categories.filter((c) => c.type === "income")],
  ] as const);

  async function pick(e: Event & { currentTarget: HTMLSelectElement }) {
    const select = e.currentTarget;
    if ((await onpick(select.value || null)) === false) select.value = value ?? "";
  }
</script>

<Select
  value={value ?? ""}
  aria-label={label}
  onchange={pick}
  class={cn(
    quiet && "h-7 border-transparent bg-transparent pl-2 hover:border-input dark:bg-transparent",
    quiet && !value && "border-dashed border-input text-muted-foreground",
    className,
  )}
  {...rest}
>
  <option value="">{none}</option>
  <!-- Until the list is loaded. -->
  {#if value && !categories.some((c) => c.name === value)}<option {value}>{value}</option>{/if}
  {#each types as [name, list] (name)}
    {#if list.length}
      <optgroup label={name}>
        {#each list as c (c.id)}<option value={c.name}>{c.name}</option>{/each}
      </optgroup>
    {/if}
  {/each}
</Select>
