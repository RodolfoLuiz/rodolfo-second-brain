const RELATIVE_BASE = "http://relative.invalid/";
const MARKUP_TYPES = /xml|html|svg/i;
const ADDRESS_ATTRIBUTES = new Set([
  "action",
  "archive",
  "background",
  "code",
  "codebase",
  "data",
  "formaction",
  "href",
  "imagesrcset",
  "longdesc",
  "manifest",
  "ping",
  "poster",
  "src",
  "srcset",
  "from",
  "to",
  "values",
]);
const LISTS = new Set(["srcset", "imagesrcset", "ping", "values", "archive"]);
const STYLED = new Set(["style", "fill", "stroke", "filter", "mask", "clip-path", "cursor"]);
const NESTED = new Set(["iframe", "frame", "object", "embed"]);
const WEB = new Set(["http:", "https:", "mailto:"]);

type Target = "local" | "data" | "web" | "forbidden";

function classify(value: string): { target: Target; url: string } {
  try {
    const url = new URL(value, RELATIVE_BASE);
    if (url.protocol === "blob:") return { target: "local", url: value };
    if (url.protocol === "data:") return { target: "data", url: value };
    if (url.host === "relative.invalid") return { target: "local", url: value };
    return { target: WEB.has(url.protocol) ? "web" : "forbidden", url: url.href };
  } catch {
    return { target: "forbidden", url: value };
  }
}

function unescapeCss(text: string): string {
  return text.replace(/\\(?:([0-9a-f]{1,6})\s?|(\r\n|[\n\r\f])|([\s\S]))/gi, (_, hex, newline, other) => {
    if (newline) return "";
    if (other) return other;
    const code = Number.parseInt(hex, 16);
    return code > 0 && code <= 0x10ffff ? String.fromCodePoint(code) : "\ufffd";
  });
}

const bare = (value: string) => value.replace(/[\t\n\r]/g, "").trim();

function remoteString(value: string): boolean {
  return /^(?:(?:https?|wss?|ftps?|file):|[/\\]{2}[^/\\\s])/i.test(bare(value));
}

function remoteUrl(value: string): boolean {
  const text = bare(value);
  if (/^[/\\]{2}/.test(text)) return true;
  return /^[a-z][a-z0-9+.-]*:/i.test(text) && !/^(?:blob|data):/i.test(text);
}

const CSS_TOKEN =
  /(\/\*[\s\S]*?(?:\*\/|$))|("(?:\\[\s\S]|[^"\\\n])*"?|'(?:\\[\s\S]|[^'\\\n])*'?)|(@?(?:\\[0-9a-f]{1,6}\s?|\\[^\n]|[-\w])+)(\()?|([\s\S])/gi;

export function sanitizeCss(css: string): string {
  const token = new RegExp(CSS_TOKEN);
  let out = "";
  let importing = false;
  let inUrl = false;
  for (let match = token.exec(css); match; match = token.exec(css)) {
    const [whole, comment, string, word, paren, other] = match;
    if (comment !== undefined) {
      out += whole;
    } else if (string !== undefined) {
      const value = unescapeCss(string.slice(1, string.endsWith(string[0] ?? '"') ? -1 : undefined));
      const data = importing && /^data:/i.test(bare(value));
      const blocked = data || (inUrl || importing ? remoteUrl(value) : remoteString(value));
      out += blocked ? '""' : whole;
      importing = false;
    } else if (word !== undefined) {
      const name = unescapeCss(word).toLowerCase();
      if (name === "@import") importing = true;
      if (paren && name === "url") {
        const body = /^\s*([^"'\s)](?:\\[\s\S]|[^\\)])*)?\)/.exec(css.slice(token.lastIndex));
        if (body) {
          const value = unescapeCss(body[1] ?? "");
          const blocked = remoteUrl(value) || (importing && /^data:/i.test(bare(value)));
          out += blocked ? 'url("")' : whole + body[0];
          token.lastIndex += body[0].length;
          importing = false;
          continue;
        }
        inUrl = true;
      }
      out += whole;
    } else {
      if (other === ")") inUrl = false;
      if (other === ";" || other === "{") importing = false;
      out += whole;
    }
  }
  return out;
}

function sanitizeAttribute(element: Element, tag: string, attribute: Attr): void {
  const name = attribute.localName.toLowerCase();
  if (attribute.name === "xmlns" || attribute.prefix === "xmlns") return;
  if (name.startsWith("on") || name === "srcdoc") {
    element.removeAttributeNode(attribute);
    return;
  }
  if (STYLED.has(name) || name.startsWith("marker")) {
    const cleaned = sanitizeCss(attribute.value);
    if (cleaned !== attribute.value) attribute.value = cleaned;
    return;
  }
  if (!ADDRESS_ATTRIBUTES.has(name)) return;
  const values = LISTS.has(name) ? attribute.value.split(/[\s,;]+/).filter(Boolean) : [attribute.value];
  const found = values.map(classify);
  const anchor = (tag === "a" || tag === "area") && name === "href";
  if (anchor) {
    const [link] = found;
    if (link?.target === "web") attribute.value = `externo:${link.url}`;
    else if (link?.target !== "local") element.removeAttributeNode(attribute);
    return;
  }
  const inert = NESTED.has(tag) || tag === "link" || tag === "script";
  const blocked = found.some(
    ({ target }) => target === "web" || target === "forbidden" || (inert && target === "data"),
  );
  if (blocked) element.removeAttributeNode(attribute);
}

function sanitizeElement(element: Element): void {
  const tag = element.localName.toLowerCase();
  if (tag === "script") {
    for (const attribute of [...element.attributes]) {
      if (["src", "href", "type"].includes(attribute.localName.toLowerCase())) element.removeAttributeNode(attribute);
    }
    element.setAttribute("type", "text/plain");
  }
  if (tag === "link") {
    const rel = (element.getAttribute("rel") ?? "").toLowerCase().split(/\s+/);
    if (rel.includes("stylesheet")) element.setAttribute("rel", "stylesheet");
    else element.removeAttribute("rel");
  }
  if (tag === "meta" && element.getAttribute("http-equiv")?.toLowerCase() !== "content-type") {
    element.removeAttribute("http-equiv");
  }
  const animated = element.getAttribute("attributeName")?.toLowerCase() ?? "";
  if (/(^|:)(href|src)$|^on/.test(animated)) {
    element.setAttribute("attributeName", "data-inert");
    for (const name of ["from", "to", "values", "by"]) element.removeAttribute(name);
  }
  for (const attribute of [...element.attributes]) sanitizeAttribute(element, tag, attribute);
  if (tag === "style" && element.textContent) {
    const cleaned = sanitizeCss(element.textContent);
    if (cleaned !== element.textContent) element.textContent = cleaned;
  }
}

export function sanitizeMarkup(source: string, type: string): string {
  const html = /^text\/html/i.test(type);
  const kind = html ? "text/html" : /svg/i.test(type) ? "image/svg+xml" : "application/xhtml+xml";
  const document = new DOMParser().parseFromString(source, kind);
  if (!html && document.getElementsByTagName("parsererror").length > 0) return "";
  for (const node of [...document.childNodes]) {
    if (node.nodeType === 7 && /href\s*=\s*["']\s*(?:[a-z][a-z0-9+.-]*:|\/\/)/i.test((node as Text).data)) {
      if (!/href\s*=\s*["']\s*blob:/i.test((node as Text).data)) node.remove();
    }
  }
  for (const element of document.querySelectorAll("*")) sanitizeElement(element);
  if (html) return `<!DOCTYPE html>${document.documentElement.outerHTML}`;
  return new XMLSerializer().serializeToString(document);
}

export async function sanitizeResource(data: unknown, type: string): Promise<unknown> {
  const css = /^text\/css/i.test(type);
  if (!css && !MARKUP_TYPES.test(type)) return data;
  const text = typeof data === "string" ? data : await (data as Blob).text();
  return css ? sanitizeCss(text) : sanitizeMarkup(text, type);
}
