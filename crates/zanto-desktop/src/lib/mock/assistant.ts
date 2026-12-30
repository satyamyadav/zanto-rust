// Models, settings of the assistant, skills and the Library, in memory.
import type { FileCopy, LibraryItem, ModelInfo, Picture, Provider, Settings, SkillText, Suggestion } from "../ipc";
import { emit } from "./event";
import * as ledger from "./ledger";

// Tests may set this before the page loads:
//   __mockSettings  parts of `Settings`, for example {assistant: {on: true, provider: "ollama", model: "mock-small"}}
//   __mockModels    the models of Ollama; "off": it isn't running
//   __mockPullHeld  a download waits, until this is false again
// A server of the user's own has two models; "mock-blind" can't use tools.
const test = globalThis as { __mockSettings?: Partial<Settings>; __mockModels?: string[] | "off"; __mockPullHeld?: boolean };

const provider = (online: boolean) => ({ address: null, window: null, keySaved: false, online, host: null });
export const DEFAULTS: Omit<Settings, "theme" | "density" | "hideAmounts" | "remindBackup" | "lastBackup"> = {
  assistant: { on: false, provider: null, model: null },
  providers: { ollama: provider(false), anthropic: provider(true), openai: provider(true), gemini: provider(true), server: provider(true) },
  envKeys: [],
  financeConsent: [],
  tuning: { temperature: null, max_tokens: null, top_p: null, seed: null, thinking: null, stop: [] },
  commandsEnabled: false,
  folders: [],
  sites: [],
  projectFolder: null,
  contextFolders: [],
  notifications: true,
  showContext: false,
  lastSkill: null,
};
export const given = () => test.__mockSettings ?? {};

const model = (name: string, remote = false): ModelInfo => ({
  name, window: 128_000, tools: true, images: false, sizeBytes: remote ? null : 4_700_000_000, remote,
});
/** As Rust decides it: only this computer isn't online. */
function at(address: string) {
  const url = URL.canParse(address) ? new URL(address) : null;
  if (!url || !/^https?:$/.test(url.protocol)) throw "Write the address like http://localhost:1234.";
  const online = !["localhost", "127.0.0.1", "[::1]"].includes(url.hostname);
  const near = !online || /^(10\.|192\.168\.)|\.local$/.test(url.hostname);
  if (url.protocol === "http:" && !near) throw "Only this Mac and your home network can use http://. Use https:// for this address.";
  return { online, host: url.host };
}
const pulled: string[] = [];
let pulls = 0;

type Change<A> = (settings: Settings, args: A) => Partial<Settings>;
const withProvider = (s: Settings, p: Provider, set: object) => ({
  providers: { ...s.providers, [p]: { ...s.providers[p], ...set } },
});
/** Each answers with the new settings. */
export const changes = {
  set_assistant: ((_, a) => {
    if (a.on && !a.model) throw "Choose a model.";
    return { assistant: a };
  }) as Change<Settings["assistant"]>,
  set_tuning: ((_, a) => a) as Change<{ tuning: Settings["tuning"] }>,
  set_provider_options: ((s, { provider: p, financeConsent, noTools, ...set }) => ({
    ...withProvider(s, p, {
      ...set,
      ...(p === "server" && set.address !== undefined && at(set.address)),
      ...(p === "server" && set.address !== s.providers.server.address && { keySaved: false }),
    }),
    ...(financeConsent !== undefined && {
      financeConsent: [...s.financeConsent.filter((x) => x !== p), ...(financeConsent ? [p] : [])],
    }),
  })) as Change<{ provider: Provider; address?: string; window?: number; financeConsent?: boolean; noTools?: string[] }>,
  set_key: ((s, a) => withProvider(s, a.provider, { keySaved: true })) as Change<{ provider: Provider; key: string }>,
  clear_key: ((s, a) => withProvider(s, a.provider, { keySaved: false })) as Change<{ provider: Provider }>,
  pick_folder: ((s, a) =>
    a.purpose === "read"
      ? { folders: [...new Set([...s.folders, "/mock/Documents"])] }
      : a.purpose === "project"
        ? { projectFolder: { path: "/mock/House", trusted: null } }
        : { contextFolders: [...s.contextFolders, { path: "/mock/Notes", on: true }] }) as Change<{ purpose: string }>,
  set_folders: ((s, a) => ({
    folders: s.folders.filter((f) => a.folders.includes(f)),
    sites: s.sites.filter((x) => a.sites.includes(x)),
  })) as Change<{ folders: string[]; sites: string[] }>,
  set_advanced: ((_, { removeProjectFolder, ...set }) => ({
    ...set,
    ...(removeProjectFolder && { projectFolder: null }),
  })) as Change<Partial<Settings> & { removeProjectFolder?: boolean }>,
  trust_project_folder: ((s, a) => ({
    projectFolder: s.projectFolder && { ...s.projectFolder, trusted: a.trusted },
  })) as Change<{ trusted: boolean }>,
};

type Item = LibraryItem & { content: unknown; deleted?: boolean };
let last = 2;
const library: Item[] = [
  {
    id: 1, title: "Trips", kind: "table", origin: "assistant", asOf: null, updatedAt: 1_798_400_000, hasFinance: false, chatId: null,
    content: { columns: [{ key: "place", label: "Place" }], rows: [{ place: "Lisbon" }, { place: "Oslo" }] },
  },
  {
    id: 2, title: "Groceries in November", kind: "text", origin: "app", asOf: ledger.TODAY, updatedAt: 1_798_300_000, hasFinance: true,
    chatId: null, content: "You spent less than in October.",
  },
];
const item = (id: number) => {
  const found = library.find((i) => i.id === id);
  if (!found) throw "This item doesn't exist any more.";
  return found;
};
const about = ({ content, deleted, ...rest }: Item): LibraryItem => rest;

type MockSkill = SkillText & { deleted?: boolean };
const skills: MockSkill[] = [
  {
    id: "own:Monthly report", name: "Monthly report", place: "own", path: "/mock/skills/Monthly report.md",
    text: "Write my monthly report in five lines.", version: "1",
  },
];
const skill = (id: string) => {
  const found = skills.find((s) => s.id === id);
  if (!found) throw "This skill doesn't exist any more.";
  return found;
};

const PIXEL: Picture = {
  mime: "image/png",
  data: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
};

export const commands = {
  list_models: (a: { provider: Provider; key: string | null; address: string | null }) => {
    const where = a.provider === "server" && a.address ? at(a.address) : { online: a.provider !== "ollama", host: null };
    const problem = (code: string) => ({ models: [], problem: { code, provider: a.provider, detail: "the mock says so" }, ...where });
    const found = (models: ModelInfo[]) => ({ models, problem: null, ...where });
    if (a.provider === "server") return a.key === "wrong" ? problem("bad_key") : found([model("mock-local"), model("mock-blind")]);
    if (a.provider === "ollama") {
      if (test.__mockModels === "off") return problem("not_running");
      return found([...(test.__mockModels ?? ["mock-small", "mock-large"]), ...pulled].map((m) => model(m)));
    }
    return a.key === "wrong" ? problem("bad_key") : found([model("mock-online", true)]);
  },
  test_model: (a: { provider: Provider; model: string; key: string | null }) =>
    a.key === "wrong"
      ? { ok: false, problem: { code: "bad_key", provider: a.provider, detail: "HTTP 401" }, window: null, tools: null, images: null, seconds: 0.2 }
      : { ok: true, problem: null, window: 128_000, tools: a.model !== "mock-blind", images: false, seconds: 1.4 },
  pull_model: async (a: { model: string }) => {
    const mine = ++pulls;
    for (let part = 1; part <= 10; part++) {
      do await new Promise((r) => setTimeout(r, 50));
      // Held by a test, so that it can't end before the test has seen it run.
      while (test.__mockPullHeld && mine === pulls);
      // Cancelled, or a newer download took its place.
      if (mine !== pulls) throw "The download was stopped.";
      emit("pull_progress", { model: a.model, done: part * 470_000_000, total: 4_700_000_000 });
    }
    pulled.push(a.model);
    return null;
  },
  cancel_pull: () => {
    pulls++;
    return null;
  },
  read_project_folder: () => ({ name: "House", skills: ["House report"], settings: ["temperature"] }),
  suggest_categories: (): Suggestion[] => [{ shop: "corner shop", category: "Groceries" }],

  list_skills: () => skills.filter((s) => !s.deleted).map(({ text, version, deleted, ...rest }) => rest),
  read_skill: (a: { id: string }) => skill(a.id),
  write_skill: (a: { id: string | null; name: string; text: string; version: string | null }) => {
    const id = `own:${a.name}`;
    if (skills.some((s) => s.id === id && !s.deleted && s.id !== a.id)) throw "There is already a skill with this name.";
    const old = a.id ? skill(a.id) : undefined;
    if (old && old.version !== a.version) return { id: old.id, version: old.version, changedOutside: true };
    const now: MockSkill = {
      id, name: a.name, place: "own", path: `/mock/skills/${a.name}.md`, text: a.text, version: String(Number(old?.version ?? 0) + 1),
    };
    if (old) Object.assign(old, now);
    else skills.push(now);
    return { id, version: now.version, changedOutside: false };
  },
  delete_skill: (a: { id: string }) => {
    skill(a.id).deleted = true;
    return null;
  },
  restore_skill: (a: { id: string }) => {
    skill(a.id).deleted = false;
    return null;
  },

  list_library: (a: { search?: string; kind?: string; offset: number; limit: number }) => {
    const search = a.search?.toLowerCase() ?? "";
    const found = library
      .filter((i) => !i.deleted && (!a.kind || i.kind === a.kind) && i.title.toLowerCase().includes(search))
      .sort((x, y) => y.updatedAt - x.updatedAt);
    return { items: found.slice(a.offset, a.offset + a.limit).map(about), total: found.length };
  },
  read_library: (a: { id: number }) => item(a.id),
  save_library: (a: Omit<Item, "id" | "updatedAt" | "hasFinance">) => {
    const now: Item = { ...a, id: ++last, updatedAt: Math.floor(Date.now() / 1000), hasFinance: a.origin === "app" };
    library.push(now);
    return about(now);
  },
  rename_library: (a: { id: number; title: string }) => {
    item(a.id).title = a.title;
    return null;
  },
  delete_library: (a: { id: number }) => {
    item(a.id).deleted = true;
    return null;
  },
  restore_library: (a: { id: number }) => {
    item(a.id).deleted = false;
    return null;
  },
  export_library: (a: { id: number }) => ({ path: `/mock/${item(a.id).title}.md` }),
  read_picture: () => PIXEL,
  save_picture: () => ({ fileId: ++last }),
  load_remote_image: () => PIXEL,
  open_path: () => null,
  which_exist: (a: { paths: string[] }) => a.paths.filter((p) => p.startsWith("/mock/")),
  list_changed_files: (): FileCopy[] => [
    { path: "/mock/House/plan.md", copy: "/mock/changed/plan.md", time: "2026-12-01 09:00" },
  ],
};
