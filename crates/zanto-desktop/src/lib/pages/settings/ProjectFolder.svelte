<script lang="ts">
  import { Button } from "$lib/components/ui/button";
  import { ipc, type ProjectContent, type Settings } from "$lib/ipc";
  import Group from "./Group.svelte";
  import Row from "./Row.svelte";

  let { settings, readonly }: { settings: Settings; readonly: boolean } = $props();

  // The two extra fields are sent besides `ProjectContent`.
  type Content = ProjectContent & { texts?: string[]; ignored?: number };
  const folder = $derived(settings.projectFolder);
  let content = $state<Content | null>(null);
  $effect(() => {
    content = null;
    if (folder?.path) ipc.readProjectFolder().then((c) => (content = c), () => {});
  });
</script>

<Group title="Project folder">
  <Row title={folder ? folder.path.split("/").pop()! : "No project folder"} hint={folder?.path ?? "The assistant reads it without asking. It can bring its own skills."}>
    {#snippet children(run)}
      <Button variant="outline" disabled={readonly} onclick={() => run(() => ipc.pickFolder("project"), null)}>{folder ? "Change folder" : "Choose folder"}</Button>
      {#if folder}<Button variant="ghost" disabled={readonly} onclick={() => run(() => ipc.setAdvanced({ removeProjectFolder: true }))}>Remove</Button>{/if}
    {/snippet}
  </Row>
  {#if folder && content}
    <Row
      title={folder.trusted === null ? `Use the skills and settings in ${content.name}?` : folder.trusted ? "Its skills and settings are used" : "Its skills and settings aren't used"}
      hint={[content.skills.length && `Skills: ${content.skills.join(", ")}.`, content.settings.length && `Settings: ${content.settings.join(", ")}.`, content.ignored && `${content.ignored} settings in this folder were ignored for your safety.`].filter(Boolean).join(" ")}
    >
      {#snippet children(run)}
        {#if folder.trusted !== true}<Button variant="outline" disabled={readonly} onclick={() => run(() => ipc.trustProjectFolder(true))}>Use them</Button>{/if}
        {#if folder.trusted !== false}<Button variant="outline" disabled={readonly} onclick={() => run(() => ipc.trustProjectFolder(false))}>Don't use them</Button>{/if}
      {/snippet}
    </Row>
    {#if content.texts?.length}
      <details class="p-4">
        <summary>Show the skill texts</summary>
        {#each content.texts as text, i (i)}
          <h4 class="mt-3 font-medium">{content.skills[i]}</h4>
          <pre class="max-h-40 overflow-auto rounded-md bg-muted p-2 text-xs whitespace-pre-wrap">{text}</pre>
        {/each}
      </details>
    {/if}
  {/if}
</Group>
