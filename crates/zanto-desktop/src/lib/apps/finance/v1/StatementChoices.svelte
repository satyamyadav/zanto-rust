<script lang="ts">
  import { untrack } from "svelte";
  import { Button } from "$lib/components/ui/button";
  import { inputClass, type Choices, type ReadResult } from "./statements";

  // The questions a file leaves open. Without them, nothing is guessed.
  let {
    result,
    given,
    busy,
    onAnswer,
  }: { result: ReadResult; given: Choices; busy: boolean; onAnswer: (c: Choices) => void } = $props();

  const FIELDS = {
    date: "Date",
    description: "Description",
    reference: "Reference",
    category: "Category",
    debit: "Money out",
    credit: "Money in",
    amount: "Amount",
    mark: "CR / DR",
    balance: "Balance",
  };

  const asks = $derived(new Set(result.asks));
  // One entry per column; "" = not used.
  let fields = $state<string[]>(
    untrack(() =>
      result.columns.map((_, i) => Object.entries(result.choices.columns ?? {}).find(([, c]) => c === i)?.[0] ?? ""),
    ),
  );
  let dayFirst = $state("");
  let decimal = $state("");
  let unsigned = $state("");
  let year = $state<number | null>(null);

  const chosen = $derived(fields.filter(Boolean));
  const ready = $derived(
    (!asks.has("columns") ||
      (chosen.includes("date") &&
        ["debit", "credit", "amount"].some((f) => chosen.includes(f)) &&
        new Set(chosen).size === chosen.length)) &&
      (!asks.has("day_first") || !!dayFirst) &&
      (!asks.has("decimal") || !!decimal) &&
      (!asks.has("unsigned_is") || !!unsigned) &&
      (!asks.has("year") || (year ?? 0) > 1900),
  );

  function answer() {
    const c: Choices = { ...given };
    if (asks.has("columns")) c.columns = Object.fromEntries(fields.flatMap((f, i) => (f ? [[f, i]] : [])));
    if (dayFirst) c.day_first = dayFirst === "day";
    if (decimal) c.decimal = decimal;
    if (unsigned) c.unsigned_is = unsigned as "in" | "out";
    if (year) c.year = year;
    onAnswer(c);
  }
</script>

<div class="space-y-3">
  <div class="overflow-x-auto rounded-md border border-border">
    <table class="w-full border-collapse text-xs">
      <thead>
        <tr class="border-b border-border text-left">
          {#each result.columns as name, i (i)}
            <th class="min-w-24 px-2 py-1.5 font-medium text-muted-foreground">
              {name}
              {#if asks.has("columns")}
                <select class={`${inputClass} mt-1 font-normal text-foreground`} aria-label={`What is ${name}?`} bind:value={fields[i]}>
                  <option value="">Not used</option>
                  {#each Object.entries(FIELDS) as [value, label] (value)}<option {value}>{label}</option>{/each}
                </select>
              {/if}
            </th>
          {/each}
        </tr>
      </thead>
      <tbody>
        {#each result.sample as row, r (r)}
          <tr class="border-b border-border/50">
            {#each result.columns as _, c (c)}<td class="px-2 py-1 tabular-nums">{row[c] ?? ""}</td>{/each}
          </tr>
        {/each}
      </tbody>
    </table>
  </div>

  {#if asks.has("columns")}
    <p class="text-xs text-muted-foreground">
      Say what each column is: a date, and an amount or separate money in and out.
    </p>
  {/if}
  <div class="grid grid-cols-2 gap-3">
    {#if asks.has("day_first")}
      <label class="block space-y-1 text-xs">
        <span class="font-medium">In a date like 01/12, which comes first?</span>
        <select class={inputClass} bind:value={dayFirst}>
          <option value="" disabled>Choose</option>
          <option value="day">The day (1 December)</option>
          <option value="month">The month (January 12)</option>
        </select>
      </label>
    {/if}
    {#if asks.has("year")}
      <label class="block space-y-1 text-xs">
        <span class="font-medium">The dates have no year. In which year does the statement end?</span>
        <input class={inputClass} type="number" min="1901" max="2100" bind:value={year} />
      </label>
    {/if}
    {#if asks.has("decimal")}
      <label class="block space-y-1 text-xs">
        <span class="font-medium">Which sign marks the decimals?</span>
        <select class={inputClass} bind:value={decimal}>
          <option value="" disabled>Choose</option>
          <option value=".">Point (1.234 is a bit more than 1)</option>
          <option value=",">Comma (1.234 is over a thousand)</option>
        </select>
      </label>
    {/if}
    {#if asks.has("unsigned_is")}
      <label class="block space-y-1 text-xs">
        <span class="font-medium">An amount without a minus sign is</span>
        <select class={inputClass} bind:value={unsigned}>
          <option value="" disabled>Choose</option>
          <option value="out">Money out</option>
          <option value="in">Money in</option>
        </select>
      </label>
    {/if}
  </div>
  <Button size="sm" disabled={!ready || busy} onclick={answer}>Continue</Button>
</div>
