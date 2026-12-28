<script lang="ts" module>
  import type { Attachment } from "$lib/ipc";

  /** A file in the ask box. `statement`: it can't be sent until the user chooses. */
  export type Chip = Attachment & { statement?: boolean };

  const LONGEST = 1568;
  const MOST_PICTURE = 20 * 1024 * 1024;

  /** Longest side 1,568 px, on white, as JPEG. */
  async function smaller(source: string): Promise<string> {
    const image = new Image();
    image.src = source;
    await image.decode();
    const scale = Math.min(1, LONGEST / Math.max(image.naturalWidth, image.naturalHeight));
    const canvas = document.createElement("canvas");
    canvas.width = Math.round(image.naturalWidth * scale);
    canvas.height = Math.round(image.naturalHeight * scale);
    const draw = canvas.getContext("2d")!;
    draw.fillStyle = "#fff";
    draw.fillRect(0, 0, canvas.width, canvas.height);
    draw.drawImage(image, 0, 0, canvas.width, canvas.height);
    return canvas.toDataURL("image/jpeg", 0.85).split(",")[1];
  }

  const size = (bytes: number) =>
    bytes < 1024 * 1024 ? `${Math.max(1, Math.round(bytes / 1024))} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`;
</script>

<script lang="ts">
  import type { Snippet } from "svelte";
  import { Button } from "$lib/components/ui/button";
  import * as Dialog from "$lib/components/ui/dialog";
  import * as Menu from "$lib/components/ui/dropdown-menu";
  import { ipc, type PickedFile, type Skill } from "$lib/ipc";
  import { nav } from "$lib/stores/nav.svelte";
  import { say } from "$lib/stores/toast.svelte";
  import Plus from "@lucide/svelte/icons/plus";
  import X from "@lucide/svelte/icons/x";

  let { items = $bindable([]), ready = $bindable(true), sent, seesPictures = null, onmodel, drops = true, skills = [], onskill, field, actions }: {
    items?: Chip[];
    /** False while the message can't be sent. */
    ready?: boolean;
    /** The files of a sent message, only to look at. Else this is the box to write in. */
    sent?: Attachment[];
    /** false: the model can't see pictures. */
    seesPictures?: boolean | null;
    /** "Choose another model". */
    onmodel?: () => void;
    /** false: a dropped file belongs to the page, not to the message. */
    drops?: boolean;
    /** Offered by "+" too. */
    skills?: Skill[];
    onskill?: (skill: Skill) => void;
    /** Where the message is typed, below the files. */
    field?: Snippet;
    /** At the end of the row of "+". */
    actions?: Snippet;
  } = $props();

  let adding = $state(0);
  $effect(() => {
    ready = adding === 0 && items.every((i) => !i.statement || i.asStatement === "read");
  });

  const shownItems = $derived<Chip[]>(sent ?? items);
  let missing = $state<string[]>([]);
  $effect(() => {
    const paths = (sent ?? []).flatMap((a) => (a.path ? [a.path] : []));
    // If it can't be asked, nothing is marked.
    if (paths.length) ipc.whichExist(paths).then((found) => (missing = paths.filter((p) => !found.includes(p))), () => {});
  });

  async function picture(source: string, name: string, bytes: number) {
    if (bytes > MOST_PICTURE) throw "This picture is larger than 20 MB.";
    let data: string;
    try {
      data = await smaller(source);
    } catch {
      throw "zanto can't open this picture on this macOS version. Save it as JPEG.";
    }
    const { fileId } = await ipc.savePicture({ mime: "image/jpeg", data });
    items.push({ fileId, name, size: bytes, isImage: true });
  }

  async function attempt(act: () => Promise<unknown>) {
    adding += 1;
    try {
      await act();
    } catch (e) {
      say(String(e));
    }
    adding -= 1;
  }

  async function add(files: PickedFile[]) {
    for (const file of files) {
      if (!file.isImage) {
        if (!items.some((i) => i.path === file.path))
          items.push({ path: file.path, name: file.name, size: file.size, isImage: false, statement: file.statement });
        continue;
      }
      await attempt(async () => {
        const found = await ipc.readPicture({ path: file.path });
        await picture(`data:${found.mime};base64,${found.data}`, file.name, file.size);
      });
    }
  }

  export const pick = () => attempt(async () => add(await ipc.pickFiles("attach")));
  export const drop = (paths: string[]) => attempt(async () => add(await ipc.acceptDropped(paths, "attach")));
  /** For `onpaste` of the ask box: takes pictures, and leaves text alone. */
  export function paste(event: ClipboardEvent) {
    const files = [...(event.clipboardData?.files ?? [])].filter((f) => f.type.startsWith("image/"));
    if (files.length === 0) return;
    event.preventDefault();
    for (const file of files) {
      attempt(async () => {
        const address = URL.createObjectURL(file);
        // The content policy allows `blob:` pictures.
        try {
          await picture(address, file.name || "Pasted picture", file.size);
        } finally {
          URL.revokeObjectURL(address);
        }
      });
    }
  }

  // A drop anywhere on the page with this box.
  $effect(() => {
    if (sent || !drops) return;
    const off = ipc.onFileDrop(drop);
    return () => void off.then((stop) => stop());
  });

  function importIt(at: number) {
    items.splice(at, 1);
    say("Choose the file on this page to import it. The assistant doesn't see it.");
    nav.go({ kind: "import" });
  }

  let viewing = $state<{ name: string; source: string | null; error: string | null } | null>(null);
  async function view(chip: Chip) {
    try {
      const found = await ipc.readPicture(chip.fileId !== undefined ? { fileId: chip.fileId } : { path: chip.path! });
      viewing = { name: chip.name, source: `data:${found.mime};base64,${found.data}`, error: null };
    } catch (e) {
      viewing = { name: chip.name, source: null, error: String(e) };
    }
  }
</script>

{#snippet chips()}
  {#each shownItems as chip, at (chip.fileId ?? chip.path)}
    {@const gone = !!chip.path && missing.includes(chip.path)}
    <div class={["max-w-full rounded-lg border bg-card px-2 py-1 text-xs", gone && "text-muted-foreground"]}>
      <div class="flex items-center gap-2">
        {#if chip.isImage}
          <button type="button" class="max-w-48 truncate font-medium underline" aria-label="Look at {chip.name}" onclick={() => view(chip)}>{chip.name}</button>
        {:else}
          <span class="max-w-48 truncate font-medium">{chip.name}</span>
        {/if}
        <span class="text-muted-foreground">{gone ? "not found" : size(chip.size)}</span>
        {#if !sent}
          <Button variant="ghost" size="icon-xs" aria-label="Remove {chip.name}" onclick={() => items.splice(at, 1)}><X /></Button>
        {/if}
      </div>
      {#if !sent && chip.isImage && seesPictures === false}
        <p>This model can't see pictures. {#if onmodel}<button type="button" class="underline" onclick={onmodel}>Choose another model</button>{/if}</p>
      {/if}
      {#if !sent && chip.statement}
        {#if chip.asStatement === "read"}
          <p>The assistant sees every line in it.</p>
        {:else}
          <p class="my-1">This looks like a bank statement.</p>
          <div class="flex flex-wrap gap-1">
            <Button size="xs" onclick={() => importIt(at)}>Import into Finance</Button>
            <Button size="xs" variant="outline" onclick={() => (items[at].asStatement = "read")}>Let the assistant read it</Button>
          </div>
          <p class="mt-1 text-muted-foreground">If it reads it, the assistant sees every line.</p>
        {/if}
      {/if}
    </div>
  {/each}
  {#if adding}<span role="status" class="text-xs text-muted-foreground">Adding…</span>{/if}
{/snippet}

{#if sent}
  <div class="flex flex-wrap items-start gap-2">{@render chips()}</div>
{:else}
  <div class="rounded-xl border border-input bg-card p-2 focus-within:ring-2 focus-within:ring-ring">
    {#if items.length || adding}<div class="mb-2 flex flex-wrap items-start gap-2">{@render chips()}</div>{/if}
    {@render field?.()}
    <div class="mt-1 flex items-center gap-2">
      {#if skills.length}
        <Menu.Root>
          <Menu.Trigger>
            {#snippet child({ props })}
              <Button {...props} variant="ghost" size="icon" aria-label="Attach a file" title="Attach a file or choose a skill"><Plus /></Button>
            {/snippet}
          </Menu.Trigger>
          <Menu.Content align="start" class="max-h-72 w-auto min-w-52">
            <Menu.Item onSelect={pick}>Attach a file…</Menu.Item>
            {#each skills as s (s.id)}
              <Menu.Item onSelect={() => onskill?.(s)}>Skill: {s.name}{s.place === "folder" ? " (House)" : ""}</Menu.Item>
            {/each}
          </Menu.Content>
        </Menu.Root>
      {:else}
        <Button variant="ghost" size="icon" aria-label="Attach a file" title="Attach a file" onclick={pick}><Plus /></Button>
      {/if}
      {@render actions?.()}
    </div>
  </div>
{/if}

<Dialog.Root open={viewing !== null} onOpenChange={(open) => !open && (viewing = null)}>
  <Dialog.Content class="max-h-[90vh] overflow-auto sm:max-w-3xl">
    <Dialog.Title>{viewing?.name}</Dialog.Title>
    {#if viewing?.source}<img src={viewing.source} alt={viewing.name} class="max-w-full" />
    {:else}<p role="alert">{viewing?.error}</p>{/if}
  </Dialog.Content>
</Dialog.Root>
