// Central site config + helpers.

/** The public texts: the same in the README, llms.txt and the app. */
export const TEXT = {
  privacy:
    "Your statements and payments are stored on your Mac. If you turn on an online assistant, what you ask and the finance data needed for the answer go to the provider you choose.",
  offline: "Finance works without the internet and without AI. With Ollama, so does the assistant.",
  permission:
    "The assistant sees files you attach or folders you allow. It asks before it changes a file. It asks before it opens a folder or a website, unless you allowed that one for good.",
  keys: "Kept in your Mac's keychain.",
  providers: "Ollama, OpenAI, Anthropic, Gemini",
} as const;

export const SITE = {
  name: "zanto",
  tagline: "Your money, on your own computer.",
  description:
    "Personal finance for the Mac: import bank and card statements, sort your spending, keep budgets and goals. " + TEXT.privacy,
  blog: "https://blog.zanto.xyz/",
  repo: "https://github.com/satyamyadav/zanto-rust",
  releases: "https://github.com/satyamyadav/zanto-rust/releases",
  linkedin: "https://www.linkedin.com/in/satyamyadav",
} as const;

// Base path (handles the GitHub Pages project subpath). Trailing slash stripped.
const base = import.meta.env.BASE_URL.replace(/\/$/, "");

/** Build an internal href that respects the configured `base`. */
export function href(path: string): string {
  const p = path.startsWith("/") ? path : `/${path}`;
  return `${base}${p}`;
}

/** The newest release, pre-releases included, read when the site is built. null: none yet. */
async function newest(): Promise<{ version: string; url: string } | null> {
  try {
    const answer = await fetch("https://api.github.com/repos/satyamyadav/zanto-rust/releases?per_page=1");
    const [r] = answer.ok ? await answer.json() : [];
    return r ? { version: r.tag_name, url: r.html_url } : null;
  } catch {
    return null;
  }
}
export const release = await newest();
