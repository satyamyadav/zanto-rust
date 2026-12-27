<script lang="ts">
  import { Switch } from "bits-ui";

  let { checked, disabled = false, label, onchange }: {
    checked: boolean;
    disabled?: boolean;
    /** The id of the title. */
    label: string;
    onchange: (on: boolean) => unknown;
  } = $props();
</script>

<Switch.Root
  bind:checked={() => checked, onchange}
  {disabled}
  aria-labelledby={label}
  class="flex h-5 w-9 items-center rounded-full bg-input p-0.5 outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-card disabled:opacity-50 data-[state=checked]:bg-primary"
>
  <Switch.Thumb class="size-4 rounded-full bg-card transition-transform data-[state=checked]:translate-x-4" />
</Switch.Root>
