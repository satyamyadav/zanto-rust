<script lang="ts">
  import { onDestroy, onMount, untrack } from "svelte";
  import Loaded from "$lib/components/Loaded.svelte";
  import PageHeader from "$lib/components/PageHeader.svelte";
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { ipc, type ChatError, type ModelInfo, type ModelTest, type Provider, type Settings } from "$lib/ipc";
  import { live } from "$lib/stores/live.svelte";
  import { nav } from "$lib/stores/nav.svelte";
  import { KEY_PAGES, LOCAL, NAMES, ONLINE, problemText, recommended, type Online } from "./settings/assistant";
  import ModelCheck from "./settings/ModelCheck.svelte";

  // Nothing is saved before "Done": leaving at any step changes nothing.
  const settings = live(ipc.getSettings, "settings");

  let step = $state<"where" | "local" | "server" | "online" | "test">("where");
  /** The user's own server, as typed. `at`: what the last list said about it. */
  let address = $state("");
  let at = $state<{ online: boolean; host: string | null } | null>(null);
  /** Models of that server that failed the test with a tool. */
  let blind = $state<string[]>([]);
  let provider = $state<Online>("openai");
  /** Typed here, kept only in this page until "Done" puts it into the keychain. */
  let key = $state("");
  let chosen = $state<{ provider: Provider; model: string } | null>(null);
  let result = $state<ModelTest>();
  let models = $state<ModelInfo[] | null>(null);
  let problem = $state<ChatError | null>(null);
  let error = $state<string | null>(null);
  let busy = $state(false);

  const hasKey = (s: Settings, p: Online) => s.providers[p].keySaved || s.envKeys.includes(p);
  const local = $derived((models ?? []).filter((m) => !m.remote));
  const best = $derived(recommended(provider, (models ?? []).map((m) => m.name)));
  const gigabytes = (bytes: number) => `${(bytes / 1e9).toFixed(1)} GB`;

  let asked = 0;
  async function list(p: Provider, typed: string | null = null, where: string | null = null) {
    const mine = ++asked;
    try {
      const answer = await ipc.listModels(p, typed, where);
      if (mine !== asked) return;
      at = answer;
      [models, problem, error] = [answer.problem ? null : answer.models, answer.problem, null];
    } catch (e) {
      if (mine === asked) error = String(e);
    }
  }
  function go(to: typeof step) {
    asked++;
    [step, models, problem, error] = [to, null, null, null];
  }

  // Looks every 3 s until Ollama answers, and then goes on by itself.
  $effect(() => {
    if (step !== "local") return;
    list("ollama");
    const timer = setInterval(() => !models && list("ollama"), 3000);
    return () => clearInterval(timer);
  });

  function online(p: Online, s: Settings) {
    provider = p;
    key = "";
    go("online");
    if (hasKey(s, p)) list(p);
  }

  // ── Another server ──
  const askServer = () => list("server", key.trim() || null, address.trim());
  function server(s: Settings) {
    key = "";
    blind = [];
    address = s.providers.server.address ?? "";
    go("server");
  }
  /** The address or key was changed: the list is of another one. */
  function typed() {
    asked++;
    models = problem = error = null;
    blind = [];
  }
  $effect(() => {
    if (chosen?.provider !== "server" || !result?.ok) return;
    const name = chosen.model;
    const without = untrack(() => blind.filter((m) => m !== name));
    blind = result.tools ? without : [...without, name];
  });

  // ── Download ──
  let pulling = $state<{ done: number; total: number } | null>(null);
  // A cancelled download answers late, when the next one may run already.
  let pulls = 0;
  async function pull() {
    const mine = ++pulls;
    error = null;
    pulling = { done: 0, total: 0 };
    try {
      await ipc.pullModel(LOCAL.name);
      await list("ollama");
    } catch (e) {
      // Cancel was pressed: that needs no error.
      if (mine === pulls) error = String(e);
    }
    if (mine === pulls) pulling = null;
  }
  function cancel() {
    pulls++;
    pulling = null;
    ipc.cancelPull();
  }
  onMount(() => {
    const off = ipc.onPullProgress((p) => {
      if (pulling) pulling = p;
    });
    return () => void off.then((stop) => stop());
  });
  onDestroy(() => {
    if (pulling) cancel();
  });

  function test(p: Provider, model: string) {
    chosen = { provider: p, model };
    result = undefined;
    go("test");
  }
  async function done() {
    busy = true;
    error = null;
    try {
      const { provider: p, model } = chosen!;
      // The address first: a new one forgets the old key.
      if (p === "server") await ipc.setProviderOptions(p, { address: address.trim(), noTools: [...blind] });
      if (p !== "ollama" && key.trim()) await ipc.setKey(p, key.trim());
      await ipc.setAssistant(true, p, model);
      key = "";
      nav.replace({ kind: "chat", chatId: null });
    } catch (e) {
      error = String(e);
    }
    busy = false;
  }
</script>

{#snippet row(name: string, note: string, mark: boolean, use: () => void)}
  <li class="flex items-center justify-between gap-3 p-3">
    <div class="min-w-0">
      <p class="font-medium break-words">{name}{#if mark}<span class="ml-2 rounded-full bg-muted px-2 py-0.5 text-xs">Recommended</span>{/if}</p>
      {#if note}<p class="text-muted-foreground">{note}</p>{/if}
    </div>
    <Button variant={mark ? "default" : "outline"} aria-label="Use {name}" onclick={use}>Use</Button>
  </li>
{/snippet}

<PageHeader title="Turn on the assistant" />
<div class="mx-auto max-w-2xl space-y-5 pb-6">
  <Loaded from={settings}>
    {#snippet children(s)}
      {#if error}<p role="alert" class="text-destructive-soft-foreground">{error}</p>{/if}

      {#if step === "where"}
        <h2 class="text-base font-semibold">Where should it run?</h2>
        <div class="grid gap-3 sm:grid-cols-2">
          <button type="button" class="space-y-2 rounded-xl border bg-card p-4 text-left outline-none hover:border-ring focus-visible:ring-3 focus-visible:ring-ring/50" onclick={() => go("local")}>
            <span class="block text-base font-semibold">On this Mac</span>
            <span class="block">Free and private. Nothing leaves your Mac. Needs the free app Ollama and about 10 GB of space. Slower, and answers are simpler. It can get amounts wrong: check them against the list it shows or the finance pages.</span>
            <span class="block text-muted-foreground">Recommended for Macs with an Apple chip and 16 GB of memory or more.</span>
          </button>
          <button type="button" class="space-y-2 rounded-xl border bg-card p-4 text-left outline-none hover:border-ring focus-visible:ring-3 focus-visible:ring-ring/50" onclick={() => online("openai", s)}>
            <span class="block text-base font-semibold">Online</span>
            <span class="block">Faster and smarter answers. You pay OpenAI, Anthropic or Google directly. What you ask, and the finance data needed to answer, is sent to them.</span>
          </button>
        </div>
      {:else if step === "local"}
        <h2 class="text-base font-semibold">On this Mac</h2>
        {#if problem}
          <div class="space-y-3 rounded-xl border bg-card p-5">
            <p role="status">{problem.code === "not_running" ? "Ollama isn't installed, or it isn't open." : problemText(problem)}</p>
            <ol class="list-decimal space-y-1 pl-5">
              <li>Get Ollama, if you don't have it.</li>
              <li>Open it.</li>
            </ol>
            <Button onclick={() => ipc.openUrl("https://ollama.com/download")}>Get Ollama</Button>
            <p class="text-muted-foreground">zanto looks for it and goes on by itself.</p>
          </div>
        {:else if models}
          {#if local.length}
            <ul class="divide-y rounded-xl border bg-card">
              {#each local as m (m.name)}
                {@render row(m.name, [m.sizeBytes ? gigabytes(m.sizeBytes) : "", m.tools === false ? "can't see your finances" : ""].filter(Boolean).join(" · "), m.name === LOCAL.name, () => test("ollama", m.name))}
              {/each}
            </ul>
          {:else}
            <p>Ollama is running. It has no model yet.</p>
          {/if}
          {#if !local.some((m) => m.name === LOCAL.name)}
            <div class="space-y-3 rounded-xl border bg-card p-5">
              <p>Suggested: <span class="font-medium">{LOCAL.name}</span></p>
              {#if pulling}
                <progress class="w-full" aria-label="Download" max={pulling.total || 1} value={pulling.total ? pulling.done : undefined}></progress>
                <p class="tabular-nums">{pulling.total ? `${gigabytes(pulling.done)} of ${gigabytes(pulling.total)}` : "Starting…"}</p>
                <Button variant="outline" onclick={cancel}>Cancel</Button>
              {:else}
                <Button onclick={pull}>Download ({LOCAL.size})</Button>
              {/if}
            </div>
          {/if}
        {:else}
          <p class="text-muted-foreground">Looking for Ollama…</p>
        {/if}
        <div class="space-y-3 rounded-xl border bg-card p-5">
          <p>Do you use LM Studio, llama.cpp, vLLM or another program that speaks the OpenAI API?</p>
          <Button variant="outline" onclick={() => { if (pulling) cancel(); server(s); }}>Another server</Button>
        </div>
        <Button variant="ghost" onclick={() => { if (pulling) cancel(); go("where"); }}>Back</Button>
      {:else if step === "server"}
        <h2 class="text-base font-semibold">Another server</h2>
        <form class="space-y-3 rounded-xl border bg-card p-5" onsubmit={(e) => { e.preventDefault(); if (address.trim()) askServer(); }}>
          <label class="block space-y-1">
            <span class="block font-medium">Address</span>
            <Input bind:value={address} placeholder="http://localhost:1234" autocomplete="off" spellcheck="false" oninput={typed} />
          </label>
          <label class="block space-y-1">
            <span class="block font-medium">Key, if the server wants one</span>
            <Input type="password" bind:value={key} autocomplete="off" spellcheck="false" oninput={typed} />
          </label>
          <p class="text-muted-foreground">The key is kept in your Mac's keychain.{s.providers.server.keySaved ? " Leave it empty to keep the saved one, if the address stays." : ""}</p>
          <Button type="submit" disabled={!address.trim()}>Continue</Button>
        </form>
        {#if problem}<p role="alert" class="text-destructive-soft-foreground">{problemText(problem)}</p>{/if}
        {#if models}
          {#if at?.online}<p>{at.host} is not this Mac, so it counts as online. zanto asks you before it sends finance data there.</p>{/if}
          {#if models.some((m) => !m.remote)}
            <h3 class="font-medium">Choose a model</h3>
            <ul class="divide-y rounded-xl border bg-card">
              {#each models.filter((m) => !m.remote) as m (m.name)}
                {@render row(m.name, m.tools === false || blind.includes(m.name) ? "can't see your finances" : "", false, () => test("server", m.name))}
              {/each}
            </ul>
          {:else}
            <p>This server has no model to use.</p>
          {/if}
        {/if}
        <Button variant="ghost" onclick={() => { key = ""; go("local"); }}>Back</Button>
      {:else if step === "online"}
        <h2 class="text-base font-semibold">Online</h2>
        <div class="flex gap-2" role="group" aria-label="Service">
          {#each ONLINE as p (p)}
            <Button variant={provider === p ? "default" : "outline"} aria-pressed={provider === p} onclick={() => online(p, s)}>{NAMES[p]}</Button>
          {/each}
        </div>
        <form class="space-y-3 rounded-xl border bg-card p-5" onsubmit={(e) => { e.preventDefault(); if (key.trim()) list(provider, key.trim()); }}>
          {#if hasKey(s, provider)}
            <p>There is already a key for {NAMES[provider]}. Paste another one only if you want to change it.</p>
          {/if}
          <Button variant="outline" onclick={() => ipc.openUrl(KEY_PAGES[provider])}>Open their page to get a key</Button>
          <label class="block space-y-1">
            <span class="block font-medium">Key</span>
            <Input type="password" bind:value={key} autocomplete="off" spellcheck="false" oninput={() => { asked++; models = problem = null; }} />
          </label>
          <p class="text-muted-foreground">The key is kept in your Mac's keychain.</p>
          <Button type="submit" disabled={!key.trim()}>Continue</Button>
        </form>
        {#if problem}<p role="alert" class="text-destructive-soft-foreground">{problemText(problem)}</p>{/if}
        {#if models}
          <h3 class="font-medium">Choose a model</h3>
          <ul class="divide-y rounded-xl border bg-card">
            {#each [...models].sort((a, b) => Number(b.name === best) - Number(a.name === best)) as m (m.name)}
              {@render row(m.name, "", m.name === best, () => test(provider, m.name))}
            {/each}
          </ul>
        {/if}
        <Button variant="ghost" onclick={() => { key = ""; go("where"); }}>Back</Button>
      {:else if chosen}
        <h2 class="text-base font-semibold">Testing {chosen.model}</h2>
        <div class="rounded-xl border bg-card p-5">
          <ModelCheck provider={chosen.provider} model={chosen.model} key={key.trim() || null} address={chosen.provider === "server" ? address.trim() : null} bind:result />
        </div>
        <div class="flex gap-2">
          <Button disabled={!result?.ok || busy} onclick={done}>Done</Button>
          <Button variant="ghost" onclick={() => { if (chosen!.provider === "ollama") go("local"); else if (chosen!.provider === "server") { go("server"); askServer(); } else { go("online"); list(provider, key.trim() || null); } }}>Back</Button>
        </div>
      {/if}
    {/snippet}
  </Loaded>
</div>
