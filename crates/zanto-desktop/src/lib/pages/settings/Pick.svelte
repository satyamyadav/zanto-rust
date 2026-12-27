<script lang="ts" generics="T extends string">
  import { RadioGroup } from "bits-ui";

  /** A choice between a few. It shows what is saved, also if saving fails. */
  let { value, options, disabled, label, onpick }: {
    value: T;
    options: [value: T, name: string][];
    disabled: boolean;
    /** The id of the title. */
    label: string;
    onpick: (value: T) => unknown;
  } = $props();
</script>

<RadioGroup.Root
  bind:value={() => value, (v) => onpick(v as T)}
  {disabled}
  orientation="horizontal"
  aria-labelledby={label}
  class="flex rounded-lg border bg-muted p-0.5"
>
  {#each options as [option, name] (option)}
    <RadioGroup.Item
      value={option}
      class="h-7 rounded-md border border-transparent px-3 whitespace-nowrap text-muted-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50 data-[state=checked]:border-border data-[state=checked]:bg-card data-[state=checked]:font-medium data-[state=checked]:text-foreground dark:data-[state=checked]:bg-accent"
    >
      {name}
    </RadioGroup.Item>
  {/each}
</RadioGroup.Root>
