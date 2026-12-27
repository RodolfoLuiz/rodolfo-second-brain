import { markdownLanguage } from "@codemirror/lang-markdown";
import { HighlightStyle, LanguageSupport, syntaxHighlighting, syntaxTree } from "@codemirror/language";
import { type EditorState, type Extension, type Range, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import { tags } from "@lezer/highlight";
import { linkKey, parseWikilink, WIKILINK } from "./links.ts";
import { palette } from "./palette.ts";

export const setMissingLinks = StateEffect.define<readonly string[]>();

const missingLinks = StateField.define<ReadonlySet<string>>({
  create: () => new Set(),
  update: (value, transaction) =>
    transaction.effects.reduce(
      (links, effect) => (effect.is(setMissingLinks) ? new Set(effect.value.map(linkKey)) : links),
      value,
    ),
});

interface Wikilink {
  from: number;
  to: number;
  title: string;
}

function isCode(state: EditorState, position: number): boolean {
  for (let node: { name: string; parent: unknown } | null = syntaxTree(state).resolveInner(position, 1); node; ) {
    if (node.name === "InlineCode" || node.name === "FencedCode" || node.name === "CodeBlock") return true;
    node = node.parent as typeof node;
  }
  return false;
}

function wikilinksBetween(state: EditorState, from: number, to: number): Wikilink[] {
  const start = state.doc.lineAt(from).from;
  const text = state.sliceDoc(start, state.doc.lineAt(to).to);
  return [...text.matchAll(WIKILINK)].flatMap((match) => {
    const title = parseWikilink(match[1] ?? "")?.title;
    const at = start + match.index;
    const escaped = text[match.index - 1] === "\\";
    return title && !escaped && !isCode(state, at) ? [{ from: at, to: at + match[0].length, title }] : [];
  });
}

export function wikilinkAt(state: EditorState, position: number): Wikilink | undefined {
  return wikilinksBetween(state, position, position).find((link) => link.from <= position && position <= link.to);
}

function decorate(view: EditorView): DecorationSet {
  const missing = view.state.field(missingLinks);
  const ranges: Range<Decoration>[] = view.visibleRanges.flatMap(({ from, to }) =>
    wikilinksBetween(view.state, from, to).map((link) => {
      const isMissing = missing.has(linkKey(link.title));
      return Decoration.mark({
        class: isMissing ? "sb-wikilink sb-missing" : "sb-wikilink",
        attributes: {
          "data-wikilink": link.title,
          title: isMissing ? "Nota não encontrada" : "Ctrl+clique ou Ctrl+Enter para abrir",
        },
      }).range(link.from, link.to);
    }),
  );
  return Decoration.set(ranges, true);
}

const wikilinkMarks = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;

    constructor(view: EditorView) {
      this.decorations = decorate(view);
    }

    update(update: ViewUpdate) {
      this.decorations = decorate(update.view);
    }
  },
  { decorations: (plugin) => plugin.decorations },
);

export const highlightStyle = HighlightStyle.define([
  { tag: tags.heading, color: palette.heading, fontWeight: "bold" },
  { tag: tags.strong, fontWeight: "bold" },
  { tag: tags.emphasis, fontStyle: "italic" },
  { tag: tags.strikethrough, textDecoration: "line-through" },
  { tag: [tags.link, tags.url], color: palette.link },
  { tag: tags.monospace, color: palette.code, fontFamily: "Consolas, monospace" },
  { tag: [tags.quote, tags.processingInstruction, tags.contentSeparator, tags.labelName], color: palette.muted },
]);

const theme = EditorView.theme(
  {
    "&": { height: "100%", color: palette.text, backgroundColor: palette.background },
    ".cm-scroller": { fontFamily: "'Segoe UI', sans-serif", lineHeight: "1.6" },
    ".cm-content": { caretColor: palette.text, padding: "12px 16px", minHeight: "100%", boxSizing: "border-box" },
    ".cm-content ::selection, .cm-line::selection": { backgroundColor: palette.selection },
    ".sb-wikilink, .sb-wikilink span": { color: palette.link, textDecoration: "underline" },
    ".sb-missing, .sb-missing span": { color: palette.missing, textDecorationStyle: "dashed" },
  },
  { dark: false },
);

export const editorLook: Extension = [
  new LanguageSupport(markdownLanguage),
  syntaxHighlighting(highlightStyle),
  missingLinks,
  wikilinkMarks,
  theme,
  EditorView.lineWrapping,
];
