import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { platform as osPlatform } from "@tauri-apps/plugin-os";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { openUrl } from "@tauri-apps/plugin-opener";

// OS platform string (e.g. "macos", "windows", "linux") so the UI can show the
// right shortcut glyphs (⌘ vs Ctrl).
export const platform = (): string => osPlatform();
export const isMac = (): boolean => osPlatform() === "macos";

export type Target = "inline" | "canvas";

export type ChatBlock =
  | { kind: "markdown"; text: string }
  | { kind: "component"; component_id: string; data: any; target: Target };

export type ChatTurn = { blocks: ChatBlock[] };

export type ComponentDecl = { id: string; schema: any };
export type StartAction = { label: string; prompt: string };
export type AppManifest = {
  id: string;
  name: string;
  description: string;
  stores: string[];
  components: ComponentDecl[];
  start_actions: StartAction[];
};

export type InteractionField = {
  name: string;
  label: string;
  type: "text" | "select" | "confirm";
  options?: string[];
};
export type InteractionStep = { fields: InteractionField[] };
export type InteractionRequest = {
  id: string;
  kind: "approval" | "form" | "confirm";
  // confirm: a yes/no question, answered with "yes" or "no"
  text?: string;
  // approval
  op?: string;
  path?: string;
  resolved?: string;
  // form
  title?: string;
  steps?: InteractionStep[];
};

export type SessionMeta = {
  id: string;
  title: string;
  workspace: string;
  app_id: string | null;
  created_at: number;
  updated_at: number;
  message_count: number;
  archived: boolean;
};

export type ProviderDto = {
  provider: string;
  model: string;
  endpoint: string | null;
  has_key: boolean;
  label: string;
  needs_key: boolean;
  default_endpoint: string | null;
  generation: GenerationParams;
};

export type ProviderInfo = {
  id: string;
  label: string;
  needs_key: boolean;
  default_endpoint: string | null;
};

export type GenerationParams = {
  temperature?: number;
  max_tokens?: number;
  top_p?: number;
  reasoning_effort?: string;
  seed?: number;
  stop_sequences?: string[];
  json_mode?: boolean;
  tool_choice?: string;
  extra_body?: unknown;
};

export type ProviderPatch = {
  provider: string;
  model: string;
  endpoint: string | null;
  generation?: GenerationParams;
};

// A context source (input): a file/dir path fed to every turn, with an enable
// toggle so it can be silenced without deleting.
export type ContextSource = { path: string; enabled: boolean };

export type Config = {
  model: string;
  endpoint: string;
  allowed_paths: string[];
  project_dir: string | null;
  context_sources: ContextSource[];
  selected_skill: string | null;
  max_context_turns: number | null;
  context_window_tokens: number;
  providers: ProviderDto[];
  active_provider: string | null;
  provider_registry: ProviderInfo[];
  generation: GenerationParams;
};

// Which on-disk skills dir a skill lives in / an editor op targets.
export type SkillScope = "project" | "global";

// A discoverable markdown skill: file stem, a short body preview, and its scope.
export type SkillDto = { name: string; preview: string; scope: SkillScope };

export type ConfigPatch = Partial<Pick<Config, "model" | "endpoint" | "max_context_turns">> & {
  providers?: ProviderPatch[];
  active_provider?: string;
  generation?: GenerationParams;
};

// A persisted display segment for a past assistant turn, mirroring `ChatSegment`
// (the runtime store type). Tool-call `args` is opaque JSON; `block` is a ChatBlock.
export type PersistedSegment =
  | { kind: "text"; text: string }
  | { kind: "reasoning"; text: string }
  | { kind: "tool_call"; id: string; name: string; args: any; output?: string; ok?: boolean; renders_as_block?: boolean }
  | { kind: "block"; block: ChatBlock };

// `blocks` carries persisted component blocks for a past assistant message
// (D1: `{ blocks: ChatBlock[] }`), restored as block segments on reopen.
// `segments` carries the full ordered display-segment list of an assistant turn
// (reasoning/tool_call/block/text) so it restores exactly as it rendered live;
// `stopped` marks an interrupted turn. Both are absent for legacy sessions, where
// the reopen path falls back to text + `blocks`. `attachments` carries any image
// or file attachments on a user message (empty/absent for legacy sessions and
// assistant messages — backward compatible). JSON key casing matches the Rust
// serde field: `is_image` (snake_case).
export type AttachmentMeta = {
  path: string;
  name: string;
  is_image: boolean;
};

// Token usage for an assistant turn: real provider counts, or a chars/4 estimate
// (estimated=true) when the provider reports none. All optional — a turn may
// report only some fields, or none.
export type TokenUsage = {
  prompt_tokens?: number;
  completion_tokens?: number;
  total_tokens?: number;
  estimated?: boolean;
};

// Payload of the `chat_done` event: the finished turn's usage plus the active
// model's context window in tokens (the session gauge's denominator). Both
// optional — an errored turn carries default-empty usage and a window is always
// present, but the UI tolerates either being absent.
export type ChatDonePayload = {
  usage?: TokenUsage;
  window_tokens?: number;
};

export type RenderMsg = {
  role: "user" | "assistant";
  text: string;
  blocks?: { blocks: ChatBlock[] } | null;
  segments?: PersistedSegment[] | null;
  stopped?: boolean | null;
  attachments?: AttachmentMeta[];
  usage?: TokenUsage | null;
};

// A filesystem entry from `browse_dir` (B1). `path = undefined` lists the
// allowed roots; passing a dir's `path` descends into it.
export type FileEntry = { name: string; path: string; isDir: boolean };

export type ToolCallEvent = { id: string; name: string; args: any };
export type ToolResultEvent = { id: string; output: string; ok: boolean };

export type ArtifactDef = {
  id: string;
  description: string;
  when_to_use: string;
  // Storage class: "view" (ephemeral, render-only, pinnable) or "file" (durable
  // document). Drives the A-5 user Pin button (shown for "view" artifacts only).
  storage: string;
  data_schema: any;
};

export type ArtifactKind = "text" | "markdown" | "image" | "json" | "html";
export type ArtifactScope = "project" | "global";

// A stored artifact's manifest entry (E4 browser list).
export type StoredArtifactRef = {
  id: string;
  kind: ArtifactKind;
  title: string;
  rel_path: string;
  scope: ArtifactScope;
  created_at: number;
};

// A stored artifact with its content. Text/markdown/json carry UTF-8 `content`;
// images carry base64 `content` with `is_image` and a `mime` hint.
export type StoredArtifact = StoredArtifactRef & {
  is_image: boolean;
  mime?: string;
  content: string;
};

// A pinned view+data artifact (4b): a catalogue view persisted to the DB so it
// can be reopened. The browser re-renders it as
// `{ kind: "component", component_id, data, target }`.
export type PinnedArtifact = {
  id: number;
  component_id: string;
  title: string | null;
  target: Target;
  created_at: number;
  data: any;
};

/** Fired on `window` after each action that may have changed an app's data. */
export const APP_CHANGED = "app-changed";
function changed<T>(result: T): T {
  window.dispatchEvent(new Event(APP_CHANGED));
  return result;
}

// Thin typed wrappers over the Tauri IPC surface (commands + events).
export const ipc = {
  sendMessage: (text: string, imagePaths: string[] = []) =>
    invoke<ChatTurn>("send_message", { text, imagePaths }),
  interruptTurn: () => invoke<void>("interrupt_turn"),
  listApps: () => invoke<AppManifest[]>("list_apps"),
  getCatalogue: () => invoke<ArtifactDef[]>("get_catalogue"),
  mountApp: (id: string) => invoke<void>("mount_app", { id }),
  unmountApp: () => invoke<void>("unmount_app"),
  queryApp: (id: string, query: string, args: any = {}) =>
    invoke<any>("query_app", { id, query, args }),
  runAppAction: (id: string, action: string, args: any = {}) =>
    invoke<any>("run_app_action", { id, action, args }).then(changed),
  notify: (title: string, body: string) => invoke<void>("notify", { title, body }),
  // `choices` are the user's answers for this file; the password is never stored.
  financeReadStatement: (path: string, accountId: number, choices: object, password: string | null) =>
    invoke<any>("finance_read_statement", { path, accountId, choices, password }),
  financeImportStatement: (path: string, accountId: number, choices: object, password: string | null) =>
    invoke<any>("finance_import_statement", { path, accountId, choices, password }).then(changed),
  // Sessions (scoped to the active app)
  listSessions: () => invoke<SessionMeta[]>("list_sessions"),
  listSessionsPage: (offset: number, limit: number) =>
    invoke<SessionMeta[]>("list_sessions_page", { offset, limit }),
  loadSession: (id: string) => invoke<RenderMsg[]>("load_session", { id }),
  loadSessionPage: (id: string, offset: number, limit: number) =>
    invoke<RenderMsg[]>("load_session_page", { id, offset, limit }),
  newSession: () => invoke<string>("new_session"),
  deleteSession: (id: string) => invoke<void>("delete_session", { id }),
  renameSession: (id: string, title: string) => invoke<void>("rename_session", { id, title }),
  archiveSession: (id: string) => invoke<void>("archive_session", { id }),
  unarchiveSession: (id: string) => invoke<void>("unarchive_session", { id }),
  listArchivedSessions: () => invoke<SessionMeta[]>("list_archived_sessions"),

  // Stored artifacts (E4 browser)
  listStoredArtifacts: (scope?: ArtifactScope) =>
    invoke<StoredArtifactRef[]>("list_stored_artifacts_cmd", { scope: scope ?? null }),
  readStoredArtifact: (id: string) =>
    invoke<StoredArtifact>("read_stored_artifact_cmd", { id }),
  // Save a copy of a stored document via a native save dialog. Resolves `true`
  // when a file was written, `false` if the user cancelled.
  saveArtifactCopy: (id: string) => invoke<boolean>("save_artifact_copy", { id }),
  // Delete a stored document artifact (blob + index entry).
  deleteStoredArtifact: (id: string) => invoke<void>("delete_stored_artifact", { id }),
  // Persist a generated markdown document to the project artifact store
  // (deliberate Save). Upserts by title. Returns the stored artifact ref.
  storeDocumentArtifact: (title: string, text: string) =>
    invoke<{ id: string; title: string }>("store_document_artifact", { title, text }),
  // Reveal a stored document's file in the OS file manager.
  revealArtifact: (id: string) => invoke<void>("reveal_artifact", { id }),

  // Pinned view+data artifacts (4b): persisted catalogue views, reopenable.
  listPinnedArtifacts: () => invoke<PinnedArtifact[]>("list_pinned_artifacts"),
  readPinnedArtifact: (id: number) =>
    invoke<PinnedArtifact>("read_pinned_artifact", { id }),
  // Pin a rendered view+data artifact from the UI (A-5). Returns the record id.
  pinArtifact: (componentId: string, data: any, title?: string) =>
    invoke<number>("pin_artifact_cmd", { componentId, data, title: title ?? null }),

  // Config
  getConfig: () => invoke<Config>("get_config"),
  listModels: (provider: string) => invoke<string[]>("list_models", { provider }),
  setConfig: (patch: ConfigPatch) => invoke<void>("set_config", { patch }),
  pickFolder: () => invoke<string | null>("pick_folder"),
  // Multi-select open-file dialog via the (already-registered) dialog plugin.
  // Returns the chosen absolute paths, or [] if cancelled.
  pickFiles: async (): Promise<string[]> => {
    const res = await invoke<string[] | string | null>("plugin:dialog|open", {
      options: { multiple: true, directory: false },
    });
    if (res == null) return [];
    return Array.isArray(res) ? res : [res];
  },
  browseDir: (path?: string) => invoke<FileEntry[]>("browse_dir", { path: path ?? null }),
  addAllowedPath: (path: string) => invoke<void>("add_allowed_path", { path }),
  addContextSource: (path: string) => invoke<void>("add_context_source", { path }),
  removeContextSource: (path: string) => invoke<void>("remove_context_source", { path }),
  toggleContextSource: (path: string, enabled: boolean) =>
    invoke<void>("toggle_context_source", { path, enabled }),
  setProjectDir: (path: string) => invoke<void>("set_project_dir", { path }),
  setApiKey: (provider: string, key: string) => invoke<void>("set_api_key", { provider, key }),
  clearApiKey: (provider: string) => invoke<void>("clear_api_key", { provider }),

  // Skills (user-selected markdown preprompts)
  listSkills: () => invoke<SkillDto[]>("list_skills"),
  setActiveSkill: (name: string | null) => invoke<void>("set_active_skill", { name }),
  // Skills editor (CRUD over the project/global skills dirs)
  readSkill: (name: string, scope: SkillScope) => invoke<string>("read_skill", { name, scope }),
  saveSkill: (name: string, scope: SkillScope, body: string, overwrite: boolean) =>
    invoke<SkillDto>("save_skill", { name, scope, body, overwrite }),
  deleteSkill: (name: string, scope: SkillScope) => invoke<void>("delete_skill", { name, scope }),
  renameSkill: (oldName: string, newName: string, scope: SkillScope) =>
    invoke<void>("rename_skill", { old: oldName, new: newName, scope }),

  // Read an image file as a data-URL (permission-checked, capped at 10 MiB).
  readImageDataUrl: (path: string) => invoke<string>("read_image_data_url", { path }),
  // Open a file with the OS default application (permission-checked).
  openPath: (path: string) => invoke<void>("open_path", { path }),

  // Open a url in the system browser via the bundled opener plugin (the single seam for plugin-opener).
  openExternal: (url: string): Promise<void> => openUrl(url),

  // HITL interaction channel (approvals + agent forms)
  respond: (requestId: string, value: unknown) => invoke<void>("respond", { requestId, value }),
  onInteractionRequest: (cb: (r: InteractionRequest) => void): Promise<UnlistenFn> =>
    listen<InteractionRequest>("interaction_request", (e) => cb(e.payload)),

  // The agent opens one of the active app's screens.
  onOpenView: (cb: (view: string) => void): Promise<UnlistenFn> =>
    listen<{ view: string }>("open_view", (e) => cb(e.payload.view)),

  // Streaming turn events: text deltas, reasoning deltas, tool calls/results,
  // component blocks, then a final `done`.
  onChatChunk: (cb: (text: string) => void): Promise<UnlistenFn> =>
    listen<{ text: string }>("chat_chunk", (e) => cb(e.payload.text)),
  onChatReasoning: (cb: (text: string) => void): Promise<UnlistenFn> =>
    listen<{ text: string }>("chat_reasoning", (e) => cb(e.payload.text)),
  onChatToolCall: (cb: (call: ToolCallEvent) => void): Promise<UnlistenFn> =>
    listen<ToolCallEvent>("chat_tool_call", (e) => cb(e.payload)),
  onChatToolResult: (cb: (result: ToolResultEvent) => void): Promise<UnlistenFn> =>
    listen<ToolResultEvent>("chat_tool_result", (e) => cb(e.payload)),
  onChatBlock: (cb: (block: ChatBlock) => void): Promise<UnlistenFn> =>
    listen<{ block: ChatBlock }>("chat_block", (e) => cb(e.payload.block)),
  onChatDone: (cb: (p: ChatDonePayload) => void): Promise<UnlistenFn> =>
    listen<ChatDonePayload>("chat_done", (e) => cb(e.payload ?? {})),
  // Emitted before `chat_done` when a turn was interrupted (Stop).
  onChatStopped: (cb: () => void): Promise<UnlistenFn> =>
    listen<null>("chat_stopped", () => cb()),
  // Emitted before `chat_done` when older history was folded into the running
  // summary to fit the model's context window (automatic context management).
  onChatSummarized: (cb: () => void): Promise<UnlistenFn> =>
    listen<null>("chat_summarized", () => cb()),

  // Native file drag-and-drop onto the window. Fires `enter`/`leave` (for the
  // dragover visual state) and `drop` (with the dropped absolute paths).
  onFileDrop: (handlers: {
    onEnter?: () => void;
    onLeave?: () => void;
    onDrop?: (paths: string[]) => void;
  }): Promise<UnlistenFn> =>
    getCurrentWebviewWindow().onDragDropEvent((e) => {
      const t = e.payload.type;
      if (t === "enter" || t === "over") handlers.onEnter?.();
      else if (t === "leave") handlers.onLeave?.();
      else if (t === "drop") {
        handlers.onLeave?.();
        handlers.onDrop?.(e.payload.paths);
      }
    }),
};
