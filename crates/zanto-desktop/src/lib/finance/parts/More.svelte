<script lang="ts" module>
  export type MoreItem = { label: string; onselect: () => unknown; destructive?: boolean };
</script>

<script lang="ts">
  import * as Menu from "$lib/components/ui/dropdown-menu";
  import { buttonVariants } from "$lib/components/ui/button";
  import Ellipsis from "@lucide/svelte/icons/ellipsis";

  let { items, label = "More", small = false }: { items: MoreItem[]; label?: string; small?: boolean } = $props();
</script>

<Menu.Root>
  <Menu.Trigger class={buttonVariants({ variant: "ghost", size: small ? "icon-sm" : "icon" })} aria-label={label} title={label}>
    <Ellipsis />
  </Menu.Trigger>
  <Menu.Content align="end" class="w-auto min-w-44">
    {#each items as item (item.label)}
      <Menu.Item variant={item.destructive ? "destructive" : "default"} class="px-2 py-1.5" onSelect={() => item.onselect()}>{item.label}</Menu.Item>
    {/each}
  </Menu.Content>
</Menu.Root>
