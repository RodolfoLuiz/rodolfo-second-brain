export const CONTEXT_CHARS = 64;
const PAGE_QUOTE_CHARS = 80;

interface Piece {
  node: Text;
  start: number;
}

export function bodyText(document: Document): { text: string; pieces: Piece[] } {
  const body = document.body ?? document.documentElement;
  const walker = document.createTreeWalker(body, 4);
  const pieces: Piece[] = [];
  let text = "";
  for (let node = walker.nextNode() as Text | null; node; node = walker.nextNode() as Text | null) {
    const parent = node.parentElement?.localName.toLowerCase();
    if (parent === "script" || parent === "style") continue;
    pieces.push({ node, start: text.length });
    text += node.data;
  }
  return { text, pieces };
}

export function rangeAt(document: Document, start: number, end: number): Range | null {
  const { text, pieces } = bodyText(document);
  if (start < 0 || end <= start || end > text.length) return null;
  const place = (offset: number, closing: boolean) =>
    pieces.findLast((piece) => (closing ? piece.start < offset : piece.start <= offset));
  const first = place(start, false);
  const last = place(end, true);
  if (!first || !last) return null;
  const range = document.createRange();
  range.setStart(first.node, start - first.start);
  range.setEnd(last.node, end - last.start);
  return range;
}

export function context(range: Range): { before: string; after: string } {
  const document = range.startContainer.ownerDocument as Document;
  const { text, pieces } = bodyText(document);
  const offset = (container: Node, at: number) => {
    const point = document.createRange();
    point.setStart(container, at);
    point.collapse(true);
    let found = 0;
    for (const { node, start } of pieces) {
      if (node === container) return start + at;
      if (point.comparePoint(node, 0) < 0) found = start + node.data.length;
    }
    return found;
  };
  const start = offset(range.startContainer, range.startOffset);
  const end = offset(range.endContainer, range.endOffset);
  return { before: text.slice(Math.max(0, start - CONTEXT_CHARS), start), after: text.slice(end, end + CONTEXT_CHARS) };
}

export function pageStart(visible: Range, isShown: (range: Range) => boolean): Range | null {
  const document = visible.startContainer.ownerDocument as Document;
  for (const { node } of bodyText(document).pieces) {
    if (!visible.intersectsNode(node)) continue;
    const from = node === visible.startContainer ? visible.startOffset : 0;
    const to = node === visible.endContainer ? visible.endOffset : node.data.length;
    for (let at = from; at < to; at++) {
      if (/\s/.test(node.data.charAt(at))) continue;
      const range = document.createRange();
      range.setStart(node, at);
      range.setEnd(node, at + 1);
      if (!isShown(range)) continue;
      range.setEnd(node, Math.min(to, at + PAGE_QUOTE_CHARS));
      return range;
    }
  }
  return null;
}
