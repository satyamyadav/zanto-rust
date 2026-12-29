<script lang="ts">
  // A question of the assistant: above the ask box, or for a form also in the answer.
  import { onMount, untrack } from "svelte";
  import { Button } from "$lib/components/ui/button";
  import { ipc, type AskAnswer, type ChatQuestion } from "$lib/ipc";
  import { draft, clearDraft } from "$lib/stores/drafts.svelte";
  import { announce, say } from "$lib/stores/toast.svelte";

  /** `over`: over the whole window, not part of a chat. */
  let { ask, inline = false, over = false }: { ask: ChatQuestion; inline?: boolean; over?: boolean } = $props();

  // One question, one component: the caller uses `{#key ask.id}`.
  const q = untrack(() => ask);
  const start = q.kind === "form" ? q.fields.flatMap((f) => (f.value ? [[f.name, f.value]] : [])) : [];
  const form = draft(`ask:${q.id}`, { values: Object.fromEntries(start) as Record<string, string> });
  const name = (path: string) => path.split("/").filter(Boolean).pop() ?? path;
  const title = q.kind === "form" ? q.title
    : q.kind === "confirm" ? q.text
    : q.kind === "command" ? "Run this command?"
    : q.kind === "site" ? `The assistant wants to open a page on ${q.host}.`
    : `The assistant wants to ${q.access} ${name(q.path)} in ${q.folder.split("/").slice(-2).join("/")}.`;

  type Choice = [label: string, value: AskAnswer, main?: boolean];
  /** The safe one comes first. */
  const choices: Choice[] =
    q.kind === "file"
      ? [["No", "no"], ["Once", "once", true], ...(q.access === "read" ? ([["In this chat", "chat"], ...(q.canAlways ? [[`Always for the folder ${name(q.folder)}`, "always"]] : [])] as Choice[]) : [])]
      : q.kind === "site" ? [["No", "no"], ["In this chat", "chat", true], [`Always for ${q.host}`, "always"]]
      : q.kind === "command" ? [["Don't run", "no"], ["Run", "run", true]]
      : q.kind === "confirm" ? [[q.no, "no"], [q.yes, "yes", true]]
      : [];

  let box: HTMLFormElement;
  /** A long yes/no question scrolls by itself, so that its buttons can have the focus
   * without moving it. The keys that move through it work from the buttons. */
  let text: HTMLParagraphElement;
  const textId = `ask-${q.id}`;
  let missing = $state("");
  let busy = false;
  async function answer(value: AskAnswer) {
    if (busy) return;
    busy = true;
    try {
      await ipc.answer(q.id, value);
      clearDraft(`ask:${q.id}`);
    } catch (e) {
      say(String(e));
      busy = false;
    }
  }
  function submit(e: SubmitEvent) {
    e.preventDefault();
    if (q.kind !== "form") return;
    const empty = q.fields.find((f) => f.required && !String(form.value.values[f.name] ?? "").trim());
    if (empty) return void (missing = `Fill in "${empty.label}".`);
    const values = q.fields.map((f) => {
      const v = String(form.value.values[f.name] ?? "");
      // A number goes as typed: zanto reads it exactly.
      return [f.name, v === "" ? null : v] as const;
    });
    void answer(Object.fromEntries(values));
  }
  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      void answer("no");
    } else if (q.kind === "confirm" && ["ArrowUp", "ArrowDown", "PageUp", "PageDown", "Home", "End"].includes(e.key)) {
      e.preventDefault();
      const page = text.clientHeight;
      const by = { ArrowUp: -40, ArrowDown: 40, PageUp: -page, PageDown: page, Home: -text.scrollHeight, End: text.scrollHeight };
      text.scrollBy({ top: by[e.key as keyof typeof by] });
    } else if (e.key === "Tab" && over) {
      const all = [...box.querySelectorAll<HTMLElement>("button, input, select, summary")];
      const [from, to] = e.shiftKey ? [all[0], all.at(-1)] : [all.at(-1), all[0]];
      if (document.activeElement === from) {
        e.preventDefault();
        to?.focus();
      }
    }
  }
  const typing = !!document.activeElement?.matches("textarea, input");
  onMount(() => {
    announce(`zanto asks: ${title}`);
    // In a chat the cursor stays with whoever is writing: Enter there only adds to the list.
    if (inline || (typing && !over)) return;
    // Whoever was typing doesn't answer by accident with the next Enter.
    (typing ? box : box.querySelector<HTMLElement>(q.kind === "form" ? "input, select" : "[data-safe]"))?.focus();
  });
  const field = "h-8 w-full min-w-0 rounded-md border border-input bg-background px-2 outline-none focus-visible:ring-2 focus-visible:ring-ring";
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions, a11y_no_noninteractive_tabindex -->
<form
  bind:this={box}
  tabindex="-1"
  aria-label="Question from the assistant"
  novalidate
  class="w-full space-y-3 rounded-xl border border-primary/50 bg-card p-4 outline-none"
  onsubmit={submit}
  {onkeydown}
>
  <div class="flex items-start justify-between gap-3">
    <p
      bind:this={text}
      id={textId}
      class={["min-w-0 font-medium break-words whitespace-pre-line", q.kind === "confirm" && "max-h-[25vh] overflow-y-auto"]}
    >{title}</p>
    {#if !inline && q.waiting}<span class="whitespace-nowrap text-muted-foreground">1 of {ask.waiting + 1}</span>{/if}
  </div>
  {#if q.kind === "file"}
    <p class="font-mono text-xs break-all text-muted-foreground">{q.path}</p>
    {#if q.preview}
      {#each [["Now", q.preview.old], ["New", q.preview.new]] as [label, text]}
        {#if text !== null}
          <p class="text-xs font-medium">{label}</p>
          <pre class="max-h-32 overflow-auto rounded-md bg-muted p-2 text-xs whitespace-pre-wrap">{text.split("\n").slice(0, 200).join("\n")}</pre>
        {/if}
      {/each}
    {/if}
  {:else if q.kind === "site"}
    <p class="font-mono text-xs break-all text-muted-foreground">{q.url}</p>
  {:else if q.kind === "command"}
    <pre class="max-h-40 overflow-auto rounded-md bg-muted p-2 font-mono text-xs whitespace-pre-wrap">{q.command}</pre>
    <p class="text-xs break-all text-muted-foreground">In {q.folder}</p>
  {:else if q.kind === "form"}
    <div class="grid max-h-60 gap-2 overflow-y-auto p-0.5 sm:grid-cols-2">
      {#each q.fields as f (f.name)}
        <label class="grid gap-1">
          <span>{f.label}{f.required ? "" : " (optional)"}</span>
          {#if f.kind === "choice"}
            <select class={field} required={f.required} bind:value={form.value.values[f.name]}>
              <option value={undefined}>Choose…</option>
              {#each f.options as option}<option value={option}>{option}</option>{/each}
            </select>
          {:else}
            <input
              class={field}
              type={f.kind === "date" ? "date" : "text"}
              inputmode={f.kind === "number" ? "decimal" : undefined}
              required={f.required}
              autocomplete="off"
              bind:value={form.value.values[f.name]}
            />
          {/if}
        </label>
      {/each}
    </div>
    {#if missing}<p role="alert" class="text-destructive-soft-foreground">{missing}</p>{/if}
  {/if}
  <div class="flex flex-wrap justify-end gap-2">
    {#if q.kind === "form"}
      <Button variant="outline" onclick={() => answer("no")}>Skip</Button>
      <Button type="submit">Send</Button>
    {:else}
      {#each choices as [label, value, main], i}
        <Button variant={main ? "default" : "outline"} data-safe={i === 0 ? "" : undefined} aria-describedby={i === 0 ? textId : undefined} onclick={() => answer(value)}>{label}</Button>
      {/each}
    {/if}
  </div>
</form>
