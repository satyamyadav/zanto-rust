<script lang="ts">
  import { onDestroy } from "svelte";
  import Loaded from "$lib/components/Loaded.svelte";
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { ipc, type Skill } from "$lib/ipc";
  import { live } from "$lib/stores/live.svelte";
  import { nav } from "$lib/stores/nav.svelte";
  import { announce, say } from "$lib/stores/toast.svelte";

  const data = live(async () => {
    const [skills, settings] = await Promise.all([ipc.listSkills(), ipc.getSettings()]);
    return { skills, house: settings.projectFolder?.path.split("/").pop() ?? "" };
  }, "settings");

  /** The skill that is open. `saved`: what is in the file. */
  let open = $state<{ id: string; path: string; version: string; name: string; text: string; saved: { name: string; text: string } } | null>(null);
  let changedOutside = $state(false);
  let error = $state<string | null>(null);
  let state_ = $state("");
  let timer: ReturnType<typeof setTimeout>;
  /** One write at a time: each needs the version of the one before. */
  let queue: Promise<void> = Promise.resolve();

  function save() {
    clearTimeout(timer);
    const skill = open;
    queue = queue.then(async () => {
      if (!skill || (skill.name === skill.saved.name && skill.text === skill.saved.text)) return;
      const { name, text } = skill;
      try {
        const done = await ipc.writeSkill(skill.id, name, text, skill.version);
        if (done.changedOutside) {
          changedOutside = true;
          return;
        }
        const renamed = done.id !== skill.id;
        Object.assign(skill, { id: done.id, version: done.version, saved: { name, text } });
        [error, state_] = [null, "Saved"];
        announce("Saved");
        if (renamed) {
          skill.path = skill.path.replace(/[^/]*$/, `${name.trim()}.md`);
          await data.reload();
        }
      } catch (e) {
        error = String(e);
      }
    });
    return queue;
  }
  function typed() {
    state_ = "";
    clearTimeout(timer);
    if (!changedOutside) timer = setTimeout(save, 1000);
  }
  async function load(id: string) {
    try {
      const { name, text, version, path } = await ipc.readSkill(id);
      open = { id, path, version, name, text, saved: { name, text } };
      [changedOutside, error, state_] = [false, null, ""];
    } catch (e) {
      error = String(e);
    }
  }
  async function choose(id: string) {
    await save();
    await load(id);
  }
  /** Writes what is here over the change from outside. */
  async function keepMine() {
    const skill = open!;
    skill.version = (await ipc.readSkill(skill.id)).version;
    changedOutside = false;
    await save();
  }
  async function create(skills: Skill[]) {
    await save();
    let name = "New skill";
    for (let i = 2; skills.some((s) => s.place === "own" && s.name === name); i++) name = `New skill ${i}`;
    try {
      const { id } = await ipc.writeSkill(null, name, "", null);
      await data.reload();
      await load(id);
    } catch (e) {
      error = String(e);
    }
  }
  async function remove() {
    await save();
    const { id, name } = open!;
    try {
      await ipc.deleteSkill(id);
    } catch (e) {
      error = String(e);
      return;
    }
    open = null;
    await data.reload();
    say(`Deleted “${name}”`, async () => {
      await ipc.restoreSkill(id);
      await data.reload();
    });
  }
  onDestroy(() => void save());
</script>

<div class="space-y-3">
  <div class="flex items-center justify-between gap-2">
    <h2 class="text-base font-semibold">Skills</h2>
    <Button variant="ghost" onclick={() => nav.go({ kind: "settings", section: "advanced" })}>Back</Button>
  </div>
  <p class="text-muted-foreground">A skill is a text that is added to the instructions of a chat, for example “Write my monthly report like this: …”.</p>
  {#if error}<p role="alert" class="text-destructive-soft-foreground">{error}</p>{/if}
  <Loaded from={data}>
    {#snippet children({ skills, house })}
      <div class="flex flex-col gap-4 @md:flex-row">
        <div class="shrink-0 space-y-2 @md:w-44">
          <Button variant="outline" class="w-full" onclick={() => create(skills)}>New</Button>
          <ul aria-label="Skills" class="space-y-0.5">
            {#each skills as skill (skill.id)}
              <li>
                <button type="button" aria-current={open?.id === skill.id ? "true" : undefined} class={["w-full rounded-md px-3 py-1.5 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring", open?.id === skill.id ? "bg-accent font-medium" : "hover:bg-muted"]} onclick={() => choose(skill.id)}>
                  <span class="block truncate">{skill.name}</span>
                  <span class="block text-xs text-muted-foreground">{skill.place === "own" ? "Yours" : house}</span>
                </button>
              </li>
            {/each}
          </ul>
          {#if !skills.length}<p class="text-muted-foreground">No skills yet.</p>{/if}
        </div>
        {#if open}
          <div class="min-w-0 flex-1 space-y-3">
            {#if changedOutside}
              <div role="alert" class="flex flex-wrap items-center gap-2 rounded-lg border p-3">
                <span>This was changed in another app. Load it?</span>
                <Button onclick={() => load(open!.id)}>Load it</Button>
                <Button variant="ghost" onclick={keepMine}>Keep mine</Button>
              </div>
            {/if}
            <Input bind:value={open.name} aria-label="Name" maxlength={60} class="bg-card" onchange={save} />
            <textarea bind:value={open.text} aria-label="Text" maxlength="20000" rows="12" class="w-full rounded-lg border border-input bg-card p-3 outline-none focus-visible:ring-3 focus-visible:ring-ring/50" oninput={typed} onblur={save}></textarea>
            <div class="flex flex-wrap items-center gap-2">
              <Button variant="outline" onclick={() => ipc.showInFinder(open!.path)}>Show in Finder</Button>
              <Button variant="ghost" onclick={remove}>Delete</Button>
              <span class="text-xs text-muted-foreground" aria-hidden="true">{state_}</span>
            </div>
          </div>
        {/if}
      </div>
    {/snippet}
  </Loaded>
</div>
