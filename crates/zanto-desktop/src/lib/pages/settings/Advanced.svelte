<script lang="ts">
  import Loaded from "$lib/components/Loaded.svelte";
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { ipc, type Tuning } from "$lib/ipc";
  import { confirm } from "$lib/stores/confirm.svelte";
  import { live } from "$lib/stores/live.svelte";
  import { nav } from "$lib/stores/nav.svelte";
  import Group from "./Group.svelte";
  import Pick from "./Pick.svelte";
  import ProjectFolder from "./ProjectFolder.svelte";
  import Row from "./Row.svelte";
  import Toggle from "./Toggle.svelte";

  let { readonly }: { readonly: boolean } = $props();

  const settings = live(ipc.getSettings, "settings");

  const NUMBERS = [
    ["temperature", "Temperature", "0 to 2. Higher: more varied answers."],
    ["max_tokens", "Longest answer", "In tokens, about three quarters of a word each."],
    ["top_p", "Top-p", "0 to 1. Lower: only the likeliest words."],
    ["seed", "Seed", "The same number makes answers more alike."],
  ] as const;

  /** Empty: the model decides. */
  function number(text: string) {
    if (!text.trim()) return null;
    const n = Number(text.replace(",", "."));
    if (!Number.isFinite(n) || n < 0) throw "Type a number, or leave it empty.";
    return n;
  }

  async function commands(on: boolean) {
    const question = {
      title: "Let the assistant run commands?",
      body: "A command can read, change or delete any file of yours, and send it anywhere. zanto shows each one and asks first. Say yes only to commands you understand.",
      action: "Allow commands",
      destructive: true,
    };
    if (on && !(await confirm(question))) return;
    await ipc.setAdvanced({ commandsEnabled: on });
  }

  async function reset() {
    const question = { title: "Reset these settings?", body: "Commands are switched off, and the model settings and the Ollama address go back to normal. Folders and skills stay.", action: "Reset these" };
    if (!(await confirm(question))) return;
    await ipc.setTuning({ temperature: null, max_tokens: null, top_p: null, seed: null, thinking: null, stop: [] });
    await ipc.setProviderOptions("ollama", { address: "", window: 0 });
    await ipc.setAdvanced({ commandsEnabled: false, showContext: false });
  }
</script>

<Loaded from={settings}>
  {#snippet children(s)}
    {@const tuning = (part: Partial<Tuning>) => ipc.setTuning({ ...s.tuning, ...part })}
    <details class="space-y-6">
      <summary class="cursor-pointer rounded-md py-1 outline-none focus-visible:ring-2 focus-visible:ring-ring">For experts. You don't need anything here.</summary>

      <Group>
        <Row title="Commands" hint="Lets the assistant run programs on your Mac. This is risky: a command can delete files or send them away. It asks before each one.">
          {#snippet children(run, label)}
            <Toggle {label} checked={s.commandsEnabled} disabled={readonly} onchange={(on) => run(() => commands(on), null)} />
          {/snippet}
        </Row>
        <Row title="Skills" hint="Texts that are added to the instructions of a chat.">
          <Button variant="outline" onclick={() => nav.go({ kind: "settings", section: "skills" })}>Open skills</Button>
        </Row>
      </Group>

      <ProjectFolder settings={s} {readonly} />

      <Group title="Context folders">
        {#each s.contextFolders as { path, on } (path)}
          <Row title={path.split("/").pop()!} hint={path}>
            {#snippet children(run, label)}
              <Toggle {label} checked={on} disabled={readonly} onchange={(to) => run(() => ipc.setAdvanced({ contextFolders: s.contextFolders.map((c) => (c.path === path ? { path, on: to } : c)) }))} />
              <Button variant="ghost" disabled={readonly} aria-label="Remove {path}" onclick={() => run(() => ipc.setAdvanced({ contextFolders: s.contextFolders.filter((c) => c.path !== path) }))}>Remove</Button>
            {/snippet}
          </Row>
        {/each}
        <Row title="Add a context folder" hint="Its text files are added to the instructions of every chat.">
          {#snippet children(run)}
            <Button variant="outline" disabled={readonly} onclick={() => run(() => ipc.pickFolder("context"), null)}>Add context folder</Button>
          {/snippet}
        </Row>
      </Group>

      <Group title="Model settings">
        {#each NUMBERS as [field, title, hint] (field)}
          <Row {title} {hint}>
            {#snippet children(run, label)}
              <Input class="w-28 bg-card text-right" aria-labelledby={label} disabled={readonly} inputmode="decimal" value={s.tuning[field] ?? ""} onchange={(e) => { const text = e.currentTarget.value; run(async () => tuning({ [field]: number(text) })); }} />
            {/snippet}
          </Row>
        {/each}
        <Row title="Thinking" hint="The model thinks before it answers. Slower.">
          {#snippet children(run, label)}
            <Pick {label} disabled={readonly} value={s.tuning.thinking === null ? "auto" : s.tuning.thinking ? "on" : "off"} options={[["auto", "Model decides"], ["on", "On"], ["off", "Off"]]} onpick={(v) => run(() => tuning({ thinking: v === "auto" ? null : v === "on" }))} />
          {/snippet}
        </Row>
        <Row title="Stop words" hint="The answer ends at one of these. Separate them with commas. OpenAI's newest models ignore these and the seed.">
          {#snippet children(run, label)}
            <Input class="w-48 bg-card" aria-labelledby={label} disabled={readonly} value={s.tuning.stop.join(", ")} onchange={(e) => { const text = e.currentTarget.value; run(() => tuning({ stop: text.split(",").map((w) => w.trim()).filter(Boolean) })); }} />
          {/snippet}
        </Row>
        <Row title="Show how full the context is" hint="How much of the chat the model can still take in.">
          {#snippet children(run, label)}
            <Toggle {label} checked={s.showContext} disabled={readonly} onchange={(showContext) => run(() => ipc.setAdvanced({ showContext }))} />
          {/snippet}
        </Row>
      </Group>

      <Group title="Ollama">
        <Row title="Address" hint="Empty: this Mac. Another computer counts as online.">
          {#snippet children(run, label)}
            <Input class="w-56 bg-card" aria-labelledby={label} disabled={readonly} placeholder="http://localhost:11434" value={s.providers.ollama.address ?? ""} onchange={(e) => { const address = e.currentTarget.value; run(() => ipc.setProviderOptions("ollama", { address })); }} />
          {/snippet}
        </Row>
        <Row title="Window" hint="How much the model reads at once, 4096 to 131072. Empty: 16384.">
          {#snippet children(run, label)}
            <Input class="w-28 bg-card text-right" aria-labelledby={label} disabled={readonly} inputmode="numeric" value={s.providers.ollama.window ?? ""} onchange={(e) => { const text = e.currentTarget.value; run(async () => ipc.setProviderOptions("ollama", { window: number(text) ?? 0 })); }} />
          {/snippet}
        </Row>
      </Group>

      <Button variant="outline" disabled={readonly} onclick={reset}>Reset these</Button>
    </details>
  {/snippet}
</Loaded>
