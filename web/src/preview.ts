import DOMPurify, { type Config, type WindowLike } from "dompurify";
import MarkdownIt, { type StateBlock, type StateCore, type StateInline, type Token } from "markdown-it";
import temml from "temml";
import { ATTACHMENT, EXTERNAL, linkKey, parseWikilink } from "./links.ts";

const MAX_FORMULA_LENGTH = 10_000;
const UNSAFE_CSS = /url\s*\(|image|expression|@|\\/i;

const markdown = new MarkdownIt({ html: false, linkify: false });
const { escapeHtml } = markdown.utils;

function findClosingDollar(source: string, from: number, end: number, delimiter: string): number {
  for (let at = from; at < end; at++) {
    if (source[at] === "\\") {
      at++;
    } else if (source.startsWith(delimiter, at)) {
      return at;
    }
  }
  return -1;
}

function inlineMath(state: StateInline, silent: boolean): boolean {
  const { src, pos, posMax } = state;
  if (src[pos] !== "$") return false;
  const delimiter = src[pos + 1] === "$" ? "$$" : "$";
  if (delimiter === "$" && /[\p{L}\p{N}]/u.test(src[pos - 1] ?? "")) return false;
  const start = pos + delimiter.length;
  const close = findClosingDollar(src, start, posMax, delimiter);
  if (close <= start) return false;
  const content = src.slice(start, close);
  if (content.includes("`")) return false;
  if (delimiter === "$" && (/^\s|\s$/.test(content) || /\d/.test(src[close + 1] ?? ""))) return false;
  if (!silent) {
    const token = state.push(delimiter === "$" ? "math_inline" : "math_display", "math", 0);
    token.content = content;
  }
  state.pos = close + delimiter.length;
  return true;
}

function blockMath(state: StateBlock, startLine: number, endLine: number, silent: boolean): boolean {
  const lineText = (line: number) =>
    state.src.slice((state.bMarks[line] ?? 0) + (state.tShift[line] ?? 0), state.eMarks[line] ?? 0).trimEnd();
  const first = lineText(startLine);
  if (!first.startsWith("$$") || (state.sCount[startLine] ?? 0) - state.blkIndent >= 4) return false;
  const lines: string[] = [];
  let line = startLine;
  let rest = first.slice(2);
  while (!rest.endsWith("$$")) {
    lines.push(rest);
    line++;
    if (line >= endLine || (state.sCount[line] ?? 0) < state.blkIndent) return false;
    rest = lineText(line);
  }
  lines.push(rest.slice(0, -2));
  const content = lines.join("\n").trim();
  if (content === "" || content.includes("$$")) return false;
  if (!silent) {
    const token = state.push("math_display", "math", 0);
    token.block = true;
    token.content = content;
    token.map = [startLine, line + 1];
    state.line = line + 1;
  }
  return true;
}

function wikilink(state: StateInline, silent: boolean): boolean {
  const match = /^\[\[([^[\]\n]+)\]\]/.exec(state.src.slice(state.pos, state.posMax));
  const link = match?.[1] ? parseWikilink(match[1]) : undefined;
  if (!match || !link) return false;
  if (!silent) {
    const token = state.push("wikilink", "a", 0);
    token.content = link.title;
    token.markup = link.label;
  }
  state.pos += match[0].length;
  return true;
}

function neutralizeLinks(state: StateCore): void {
  for (const block of state.tokens) {
    let openLink: Token | undefined;
    for (const token of block.children ?? []) {
      if (token.type === "link_open") {
        openLink = token;
        const url = String(token.attrGet("href") ?? "");
        token.attrs = [];
        if (EXTERNAL.test(url)) {
          token.attrs = [
            ["class", "sb-external"],
            ["role", "link"],
            ["tabindex", "0"],
            ["data-external", url],
            ["title", url],
          ];
        } else {
          token.tag = "span";
        }
      } else if (token.type === "link_close") {
        token.tag = openLink?.tag ?? "a";
        openLink = undefined;
      } else if (token.type === "image" || token.type === "wikilink") {
        token.meta = { insideLink: openLink !== undefined };
      }
    }
  }
}

function renderMath(source: string, displayMode: boolean): string {
  const delimiter = displayMode ? "$$" : "$";
  if (source.length <= MAX_FORMULA_LENGTH) {
    try {
      return temml.renderToString(source, {
        displayMode,
        throwOnError: true,
        trust: false,
        maxExpand: 200,
        maxSize: [20, 200],
      });
    } catch {}
  }
  return `<code class="sb-math-error" title="Fórmula inválida">${escapeHtml(delimiter + source + delimiter)}</code>`;
}

markdown.block.ruler.before("fence", "math_display", blockMath, { alt: ["paragraph", "blockquote", "list"] });
markdown.inline.ruler.after("escape", "math_inline", inlineMath);
markdown.inline.ruler.before("link", "wikilink", wikilink);
markdown.core.ruler.push("neutralize_links", neutralizeLinks);

markdown.renderer.rules.math_inline = (tokens, index) => renderMath(tokens[index]?.content ?? "", false);
markdown.renderer.rules.math_display = (tokens, index) => renderMath(tokens[index]?.content ?? "", true);
markdown.renderer.rules.wikilink = (tokens, index) => {
  const token = tokens[index] as Token;
  const title = escapeHtml(token.content);
  const label = escapeHtml(token.markup);
  if (token.meta?.insideLink) return label;
  return `<a class="sb-wikilink" role="link" tabindex="0" data-wikilink="${title}">${label}</a>`;
};
markdown.renderer.rules.image = (tokens, index, options, env) => {
  const token = tokens[index] as Token;
  const url = String(token.attrGet("src") ?? "");
  const alt = markdown.renderer.renderInlineAsText(token.children ?? [], options, env);
  const sha256 = ATTACHMENT.exec(url)?.[1];
  if (sha256) return `<img data-attachment="${sha256.toLowerCase()}" alt="${escapeHtml(alt)}">`;
  const label = escapeHtml(alt || url);
  if (!EXTERNAL.test(url) || token.meta?.insideLink) return `<span>${label}</span>`;
  const target = escapeHtml(url);
  return `<a class="sb-external" role="link" tabindex="0" data-external="${target}" title="${target}">${label}</a>`;
};

const SANITIZE: Config & { RETURN_DOM_FRAGMENT: true } = {
  ALLOWED_TAGS: (
    "#text a blockquote br code em h1 h2 h3 h4 h5 h6 hr img li ol p pre s span strong table tbody td th thead tr ul " +
    "math menclose merror mfrac mi mmultiscripts mn mo mover mpadded mphantom mprescripts mroot mrow ms mspace " +
    "msqrt mstyle msub msubsup msup mtable mtd mtext mtr munder munderover none"
  ).split(" "),
  ALLOWED_ATTR: (
    "alt class role tabindex title start data-attachment data-css data-external data-wikilink " +
    "accent accentunder columnalign columnspacing columnspan depth display displaystyle fence form height " +
    "largeop linethickness lspace mathvariant maxsize minsize movablelimits notation rowalign rowspacing " +
    "rowspan rspace scriptlevel separator stretchy symmetric voffset width"
  ).split(" "),
  ADD_URI_SAFE_ATTR: ["data-css", "data-external", "data-wikilink"],
  ALLOW_DATA_ATTR: false,
  RETURN_DOM_FRAGMENT: true,
};

export interface PreviewOptions {
  attachmentBaseUrl: string;
  missingLinks: ReadonlySet<string>;
}

export function createPreviewRenderer(window: WindowLike) {
  const purifier = DOMPurify(window);
  return (text: string, { attachmentBaseUrl, missingLinks }: PreviewOptions): DocumentFragment => {
    const html = markdown.render(text).replaceAll(' style="', ' data-css="');
    const fragment = purifier.sanitize(html, SANITIZE) as unknown as DocumentFragment;
    for (const element of fragment.querySelectorAll("[data-css]")) {
      const css = element.getAttribute("data-css") ?? "";
      element.removeAttribute("data-css");
      if ("style" in element && !UNSAFE_CSS.test(css)) (element as HTMLElement).style.cssText = css;
    }
    for (const image of fragment.querySelectorAll("img")) {
      const sha256 = image.getAttribute("data-attachment") ?? "";
      image.removeAttribute("data-attachment");
      if (sha256) image.setAttribute("src", attachmentBaseUrl + sha256);
    }
    const missing = new Set([...missingLinks].map(linkKey));
    for (const link of fragment.querySelectorAll("[data-wikilink]")) {
      if (missing.has(linkKey(link.getAttribute("data-wikilink") ?? ""))) {
        link.classList.add("sb-missing");
        link.setAttribute("title", "Nota não encontrada");
      }
    }
    return fragment;
  };
}
