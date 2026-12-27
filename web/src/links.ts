export const WIKILINK = /\[\[([^[\]\n]+)\]\]/g;
export const ATTACHMENT = /^attachment:([0-9a-f]{64})$/i;
export const SHA256 = /^[0-9a-f]{64}$/;
export const EXTERNAL = /^(https?|mailto):/i;

export interface WikilinkText {
  title: string;
  label: string;
}

export function parseWikilink(inner: string): WikilinkText | undefined {
  const pipe = inner.indexOf("|");
  const title = (pipe < 0 ? inner : inner.slice(0, pipe).replace(/\\+$/, "")).trim();
  const alias = pipe < 0 ? "" : inner.slice(pipe + 1).trim();
  return title ? { title, label: alias || title } : undefined;
}

export function linkKey(title: string): string {
  return title.trim().split(/\s+/).join(" ").toUpperCase().toLowerCase();
}
