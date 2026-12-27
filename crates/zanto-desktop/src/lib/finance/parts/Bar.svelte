<script lang="ts">
  /** A share of a whole. The numbers stand next to it, so it says nothing to VoiceOver. */
  let { share, tone = "plain" }: { share: number; tone?: "plain" | "almost" | "over" | "good" } = $props();

  const colour = { plain: "bg-muted-foreground/60", almost: "bg-warning", over: "bg-destructive", good: "bg-success" };
</script>

<div class="h-1.5 overflow-hidden rounded-full bg-muted" aria-hidden="true">
  <div class="h-full rounded-r-full {colour[tone]}" style:width="{Math.min(1, Math.max(0, share)) * 100}%"></div>
</div>
