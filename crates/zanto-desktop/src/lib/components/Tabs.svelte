<script lang="ts" generics="Id extends string">
  let { label, tabs, open, onpick }: {
    label: string;
    tabs: { id: Id; name: string; count?: number }[];
    open: Id;
    onpick: (id: Id) => void;
  } = $props();
</script>

<nav aria-label={label} class="flex flex-wrap border-b">
  {#each tabs as { id, name, count } (id)}
    <button
      type="button"
      aria-current={open === id ? "true" : undefined}
      class={[
        "-mb-px flex items-center gap-2 border-b-2 px-2 py-2 @md:px-3 outline-none focus-visible:ring-2 focus-visible:ring-ring",
        open === id ? "border-primary font-medium" : "border-transparent text-muted-foreground hover:text-foreground",
      ]}
      onclick={() => onpick(id)}
    >
      {name}
      {#if count}<span class="rounded-full bg-muted px-1.5 text-xs text-foreground tabular-nums">{count.toLocaleString()}</span>{/if}
    </button>
  {/each}
</nav>
