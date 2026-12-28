// Text from the model becomes a list of parts, which `chat/Markdown.svelte` draws with its own
// elements. It is never put into the page as HTML.
import { marked, type Token, type Tokens } from "marked";

export type { Token, Tokens };
export const parse = (text: string): Token[] => marked.lexer(text);

const NAMED: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', "#39": "'", nbsp: "\u00a0" };
export const plain = (text: string) => text.replace(/&(amp|lt|gt|quot|#39|nbsp);/g, (_, n) => NAMED[n]);

/** A full path on the Mac, written as code. */
export const isPath = (text: string) => /^(\/|~\/)[^/\n]+\/[^\n]*$/.test(text);
/** All the paths a text names, for one question to the Mac per message. */
export function paths(text: string): string[] {
  const found = new Set<string>();
  marked.walkTokens(parse(text), (t) => {
    if (t.type === "codespan" && isPath(t.text)) found.add(t.text);
  });
  return [...found];
}

/** The address of a web link; null for anything else. */
export function web(href: string): URL | null {
  const url = URL.parse(href);
  return url && (url.protocol === "http:" || url.protocol === "https:") ? url : null;
}
