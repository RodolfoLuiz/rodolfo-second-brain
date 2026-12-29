import { compare } from "foliate/epubcfi.js";
import { Overlayer } from "foliate/overlayer.js";
import "foliate/view.js";
import type { TocItem, View } from "foliate/view.js";
import type { Anchor, Layout, Mark, MarkAction, ReaderCommand, ReaderMessage, TocEntry } from "./messages.ts";
import { sanitizeResource } from "./sanitize.ts";
import { bookStyles } from "./styles.ts";
import { bodyText, context, pageStart, rangeAt } from "./text.ts";
import { createToolbar, SHORTCUTS } from "./toolbar.ts";
import { createGestures, type Edges, EVERY_EDGE } from "./wheel.ts";

const COLORS = { yellow: "#ffd400", green: "#3ccf5e", blue: "#48b9f5", pink: "#ff6fae" };
const HOST_KEYS = new Set(["escape", "t", "m", "b", "+", "=", "-", "f1", "f6", "f11", "/"]);
const HOST_CONTROL_KEYS = new Set(["1", "2", "3", "4", "5", "f", "p", "n", "s", "e"]);
const MAX_HITS = 500;
const MAX_TOC = 2000;
const ARROW_STEP = 60;
const LINE_STEP = 16;
// Text repeated when a screen is turned, so that no line is lost in the cut.
const SCREEN_OVERLAP = 48;
const SCROLL_IDLE = 300;

type Command<T extends ReaderCommand["type"]> = Extract<ReaderCommand, { type: T }>;
interface Place {
  range: Range;
  atStart: boolean;
}
type Target =
  { kind: "selection"; anchor: Anchor; clear: () => void } | { kind: "mark"; id: string; cfi: string; anchor?: Anchor };

export function startReader(view: Window): void {
  const page = view.document;
  const { hostOrigin = "", off = "" } = page.body.dataset;
  const weakened = new Set(off.split(","));
  const send = (message: ReaderMessage) => view.parent.postMessage(message, hostOrigin);

  if (weakened.has("sandbox")) {
    const set = Element.prototype.setAttribute;
    HTMLIFrameElement.prototype.setAttribute = function (name: string, value: string) {
      set.call(this, name, name === "sandbox" ? `allow-same-origin ${"allow-scripts"}` : value);
    };
  }

  const gutter = (id: string, label: string, glyph: string, forward: boolean) => {
    const button = page.createElement("button");
    button.id = id;
    button.type = "button";
    button.className = "gutter";
    button.setAttribute("aria-label", label);
    button.title = label;
    button.textContent = glyph;
    button.addEventListener("click", () => turn(forward));
    return button;
  };
  const stage = page.createElement("main");
  stage.id = "stage";
  page.body.append(
    gutter("previous", "Página anterior", "‹", false),
    stage,
    gutter("next", "Próxima página", "›", true),
  );
  const toolbar = createToolbar(page, (action) => act(action));

  let reader: View | null = null;
  let bookId = "";
  let readOnly = false;
  let target: Target | null = null;
  let marks = new Map<string, Mark>();
  let userMoves = 0;
  let search = 0;
  const gesture = createGestures();
  let textSize = 100;
  let layout: Layout = { scrolled: true, width: 720, spacing: 0 };
  let place: Place | null = null;
  let held: Place | null = null;
  let resizing = 0;
  let reported = 0;
  let quiet = false;
  let turns: Promise<unknown> = Promise.resolve();
  let waiting = 0;
  const documents = new Map<number, Promise<Document>>();

  const hide = () => {
    target = null;
    toolbar.hide();
  };

  const act = (action: MarkAction) => {
    const chosen = target;
    if (!chosen || readOnly) return;
    if (chosen.kind === "mark" && (!chosen.anchor || action === "remove" || action === "note")) {
      send({ type: "markCommand", bookId, id: chosen.id, action });
    } else {
      if (action === "remove" || !chosen.anchor) return;
      const style = action === "note" ? "yellow" : action;
      send({ type: "mark", bookId, anchor: chosen.anchor, style, note: action === "note" });
      if (chosen.kind === "selection") chosen.clear();
    }
    hide();
    reader?.renderer.getContents()[0]?.doc.getSelection()?.removeAllRanges();
  };

  // Whoever moves in the book after a layout change is not brought back.
  const forget = () => {
    held = null;
    view.clearTimeout(resizing);
  };

  const move = async (action: () => Promise<unknown>) => {
    forget();
    userMoves++;
    try {
      await action();
    } finally {
      userMoves--;
    }
  };

  const scroller = (): HTMLElement | null => {
    const book = reader;
    if (!book?.renderer.scrolled) return null;
    const frame = book.renderer.getContents()[0]?.doc.defaultView?.frameElement;
    return frame?.parentElement?.parentElement ?? null;
  };

  const edges = (): Edges => {
    const box = scroller();
    if (!box) return EVERY_EDGE;
    return { start: box.scrollTop <= 1, end: box.scrollHeight - box.clientHeight - box.scrollTop <= 2 };
  };

  const hasNeighbour = (book: View, forward: boolean): boolean => {
    const { sections } = book.book;
    const step = forward ? 1 : -1;
    for (let index = (book.renderer.getContents()[0]?.index ?? 0) + step; sections[index]; index += step) {
      if (sections[index]?.linear !== "no") return true;
    }
    return false;
  };

  const paged = (action: (book: View) => Promise<unknown>, always = false) => {
    hide();
    const book = reader;
    if (!book || (waiting >= 2 && !always)) return;
    waiting++;
    turns = turns
      .then(() => move(() => action(book)))
      .catch(() => undefined)
      .finally(() => waiting--);
  };

  const turn = (forward: boolean, always = false) =>
    paged(async (book) => {
      const box = scroller();
      // The engine locks up when asked for a chapter that does not exist.
      if (box && edges()[forward ? "end" : "start"] && !hasNeighbour(book, forward)) return;
      const distance = box ? Math.max(ARROW_STEP, box.clientHeight - SCREEN_OVERLAP) : undefined;
      await (forward ? book.next(distance) : book.prev(distance));
    }, always);

  const around = (range: Range): DOMRect => {
    const rect = range.getBoundingClientRect();
    const frame = range.startContainer.ownerDocument?.defaultView?.frameElement?.getBoundingClientRect();
    return new DOMRect(rect.left + (frame?.left ?? 0), rect.top + (frame?.top ?? 0), rect.width, rect.height);
  };

  const isShown = (range: Range): boolean => {
    const bounds = stage.getBoundingClientRect();
    return [...range.getClientRects()].some((rect) => {
      const frame = range.startContainer.ownerDocument?.defaultView?.frameElement?.getBoundingClientRect();
      const x = rect.left + (frame?.left ?? 0) + rect.width / 2;
      const y = rect.top + (frame?.top ?? 0) + rect.height / 2;
      return rect.width > 0 && x > bounds.left && x < bounds.right && y > bounds.top && y < bounds.bottom;
    });
  };

  // The engine leaves out a line cut by the top of the screen, even one that can still be read.
  const topOfScreen = (scrolled = false): Range | null => {
    const seen = reader?.lastLocation?.range ?? null;
    const box = scroller();
    const doc = reader?.renderer.getContents()[0]?.doc;
    const frame = doc?.defaultView?.frameElement;
    if (!seen || !box || !doc || !frame) return seen;
    const top = box.getBoundingClientRect().top - frame.getBoundingClientRect().top;
    const range = doc.createRange();
    const readable = (rect: DOMRect | undefined) => !!rect && rect.width > 0 && rect.top + rect.height / 2 > top;
    const walker = doc.createTreeWalker(doc.body, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode() as Text | null; node; node = walker.nextNode() as Text | null) {
      if (!node.data.trim()) continue;
      range.selectNodeContents(node);
      if (![...range.getClientRects()].some(readable)) continue;
      let low = 0;
      let high = node.length - 1;
      while (low < high) {
        const middle = (low + high) >> 1;
        range.setStart(node, middle);
        range.setEnd(node, middle + 1);
        const rect = range.getClientRects()[0];
        if (rect && rect.top + rect.height / 2 > top) high = middle;
        else low = middle + 1;
      }
      if (!scrolled && seen.comparePoint(node, low) >= 0) return seen;
      range.setStart(node, low);
      if (scrolled) range.setEnd(doc.body, doc.body.childNodes.length);
      else range.setEnd(seen.endContainer, seen.endOffset);
      return range;
    }
    return seen;
  };

  const restore = () => {
    turns = turns
      .then(async () => {
        const book = reader;
        const content = book?.renderer.getContents()[0];
        const kept = held;
        held = null;
        if (!book || !content || !kept || kept.range.startContainer.ownerDocument !== content.doc) return;
        const { range } = kept;
        const line = range.cloneRange();
        const { startContainer: node, startOffset } = range;
        if (node.nodeType === Node.TEXT_NODE) line.setEnd(node, Math.min((node as Text).length, startOffset + 40));
        const selection = content.doc.getSelection();
        const selected = selection?.isCollapsed === false ? selection.getRangeAt(0).cloneRange() : null;
        await book.renderer.goTo({ index: content.index, anchor: () => (kept.atStart ? 0 : line) });
        if (!selected) return;
        selection?.removeAllRanges();
        selection?.addRange(selected);
      })
      .catch(() => undefined);
  };

  const here = (range: Range): Place => ({
    range: range.cloneRange(),
    atStart: scroller() !== null && edges().start,
  });

  const keepPlace = (change: () => void) => {
    hide();
    const range = topOfScreen();
    held ??= range && here(range);
    change();
    view.requestAnimationFrame(() => view.requestAnimationFrame(restore));
  };

  const documentOf = (book: View, index: number) => {
    let found = documents.get(index);
    if (!found) {
      const create = book.book.sections[index]?.createDocument;
      if (!create) return Promise.reject(new Error("no section"));
      found = create();
      documents.set(index, found);
    }
    return found;
  };

  const report = (reason: string, scrolled = false) => {
    const book = reader;
    const location = book?.lastLocation;
    const contents = book?.renderer.getContents()[0];
    if (!book || !location || !contents) return;
    const chapter = location.tocItem?.label?.trim() ?? "";
    const screen = topOfScreen(scrolled) ?? location.range;
    if (!held) place = here(screen);
    const start = pageStart(screen, isShown);
    const anchor: Anchor = start
      ? { cfi: book.getCFI(contents.index, start), quote: start.toString(), ...context(start), chapter }
      : { cfi: location.cfi, quote: "", before: "", after: "", chapter };
    const bookmarks = [...marks.values()]
      .filter((mark) => mark.style === "bookmark")
      .filter((mark) => {
        try {
          const { index, anchor: resolve } = book.resolveCFI(mark.cfi);
          if (index !== contents.index) return false;
          const range = resolve(contents.doc);
          if (scrolled) return isShown(range);
          const { range: page } = location;
          return page.comparePoint(range.startContainer, range.startOffset) === 0;
        } catch {
          return false;
        }
      })
      .map((mark) => mark.id);
    const moved = userMoves > 0 || reason === "page" || reason === "snap" || reason === "scroll";
    const box = scroller();
    if (box && !scrolled) reported = box.scrollTop;
    const finished = box !== null && edges().end && !hasNeighbour(book, true);
    const read = Number.isFinite(location.fraction) ? Math.min(1, Math.max(0, location.fraction as number)) : 0;
    const fraction = finished ? 1 : read;
    send({ type: "relocated", bookId, page: anchor, fraction, moved, bookmarks });
  };

  // The engine only reports a scroll some time after it stops, and the reader may leave before that.
  const reportNow = () => {
    const box = scroller();
    if (box && waiting === 0 && !held && Math.abs(box.scrollTop - reported) > 1) report("scroll", true);
  };

  const onKey = (event: KeyboardEvent) => {
    const key = event.key.toLowerCase();
    if (event.altKey) return;
    if (event.ctrlKey || HOST_KEYS.has(key)) reportNow();
    if (key.startsWith("arrow")) forget();
    if (event.ctrlKey || event.metaKey) {
      if (!HOST_CONTROL_KEYS.has(key)) return;
      event.preventDefault();
      send({ type: "key", key, ctrl: true, shift: event.shiftKey });
      return;
    }
    const pressed = (event.target as Element | null)?.localName === "button";
    if (pressed && (key === " " || key === "enter")) return;
    const action = SHORTCUTS[key];
    if (toolbar.visible() && action) {
      event.preventDefault();
      act(action);
      return;
    }
    if (toolbar.visible() && key === "escape") {
      event.preventDefault();
      hide();
      reader?.renderer.getContents()[0]?.doc.getSelection()?.removeAllRanges();
      return;
    }
    if (event.shiftKey && key.startsWith("arrow")) return;
    if (key === "arrowright" || key === "arrowleft") {
      event.preventDefault();
      turn((key === "arrowright") !== (reader?.book.dir === "rtl"));
    } else if ((key === "arrowdown" || key === "arrowup") && scroller()) {
      event.preventDefault();
      const down = key === "arrowdown";
      if (!edges()[down ? "end" : "start"]) scroller()?.scrollBy({ top: down ? ARROW_STEP : -ARROW_STEP });
      else if (!event.repeat) turn(down);
    } else if (key === "pagedown" || (key === " " && !event.shiftKey)) {
      event.preventDefault();
      turn(true);
    } else if (key === "pageup" || (key === " " && event.shiftKey)) {
      event.preventDefault();
      turn(false);
    } else if (HOST_KEYS.has(key)) {
      event.preventDefault();
      send({ type: "key", key, ctrl: false, shift: event.shiftKey });
    }
  };

  const onWheel = (event: WheelEvent) => {
    if (event.ctrlKey) return;
    const box = scroller();
    forget();
    const sideways = Math.abs(event.deltaX) > Math.abs(event.deltaY);
    if (box && sideways) return;
    const delta = sideways ? event.deltaX : event.deltaY;
    const clock = (event.view ?? view).performance;
    const step = gesture(delta, clock.timeOrigin + event.timeStamp, edges());
    if (step === "free" && box) {
      const outside = event.currentTarget === page && !stage.contains(event.target as Node);
      if (outside) box.scrollBy({ top: event.deltaMode === event.DOM_DELTA_LINE ? delta * LINE_STEP : delta });
      return;
    }
    event.preventDefault();
    if (step === "turn" && !(box && waiting > 0)) turn(delta > 0, true);
  };

  const watchScroll = (book: View) => {
    let idle = 0;
    book.renderer.addEventListener("scroll", () => {
      const box = scroller();
      if (!box) return;
      if (Math.abs(box.scrollTop - reported) > 1) hide();
      view.clearTimeout(idle);
      idle = view.setTimeout(() => {
        const content = book.renderer.getContents()[0];
        const now = scroller();
        if (book !== reader || !content || !now) return;
        // The engine skips the report of the first scroll after it places the text.
        if (Math.abs(now.scrollTop - reported) > 1) now.dispatchEvent(new Event("scroll"));
        else if (!toolbar.visible()) onSelection(content.doc, content.index);
      }, SCROLL_IDLE);
    });
  };

  const applyLayout = (book: View) => {
    book.renderer.setStyles(bookStyles(textSize, layout.spacing, layout.scrolled));
    book.renderer.setAttribute("max-inline-size", `${layout.width}px`);
    book.renderer.setAttribute("margin", layout.scrolled ? "0px" : "28px");
    book.renderer.setAttribute("flow", layout.scrolled ? "scrolled" : "paginated");
  };

  const onSelection = (doc: Document, index: number) => {
    if (quiet) return;
    const book = reader;
    const selection = doc.getSelection();
    const range = selection && !selection.isCollapsed && selection.rangeCount > 0 ? selection.getRangeAt(0) : null;
    if (!book || readOnly || !range || !range.toString().trim()) {
      if (target?.kind === "selection") hide();
      return;
    }
    const cfi = book.getCFI(index, range);
    const existing = [...marks.values()].find((mark) => mark.cfi === cfi && mark.style !== "bookmark");
    const chapter = book.getProgressOf(index, range).tocItem?.label?.trim() ?? "";
    const anchor = { cfi, quote: range.toString(), ...context(range), chapter };
    if (existing) {
      target = { kind: "mark", id: existing.id, cfi, anchor };
    } else {
      target = { kind: "selection", anchor, clear: () => selection?.removeAllRanges() };
    }
    if (scroller() && !isShown(range)) return;
    toolbar.show(around(range), target.kind === "mark");
  };

  const onLoad = (doc: Document, index: number) => {
    let pending = 0;
    let pressed = false;
    const later = () => {
      view.clearTimeout(pending);
      pending = view.setTimeout(() => {
        if (!pressed) onSelection(doc, index);
      }, 120);
    };
    doc.addEventListener("selectionchange", later);
    doc.addEventListener("pointerdown", () => {
      pressed = true;
      quiet = false;
      forget();
      hide();
    });
    doc.addEventListener("pointerup", () => {
      pressed = false;
      later();
    });
    doc.addEventListener("keydown", onKey);
    doc.documentElement.addEventListener("mouseleave", reportNow);
    doc.addEventListener("wheel", onWheel, { passive: false });
    const link = (event: Event) => (event.target as Element | null)?.closest?.("a, area") ?? null;
    doc.addEventListener("auxclick", (event) => {
      if (link(event)) event.preventDefault();
    });
    doc.addEventListener(
      "click",
      (event) => {
        const found = link(event);
        if (!found) return;
        event.preventDefault();
        const outside = found.getAttributeNS("http://www.w3.org/1999/xlink", "href");
        if (!found.hasAttribute("href") && outside?.startsWith("externo:")) {
          send({ type: "external", bookId, url: outside.slice("externo:".length) });
        }
      },
      true,
    );
  };

  const addOverlay = (book: View, mark: Mark, remove = false) =>
    mark.style === "bookmark"
      ? Promise.resolve()
      : book.addAnnotation({ value: mark.cfi }, remove).catch(() => undefined);

  const draw = (rects: Iterable<DOMRect>, options: { mark: Mark }): SVGElement => {
    const { mark } = options;
    const group = page.createElementNS("http://www.w3.org/2000/svg", "g");
    group.setAttribute("data-mark", mark.id);
    group.setAttribute("data-style", mark.style);
    const list = [...rects];
    if (mark.style === "underline") group.append(Overlayer.underline(list, { color: "#0550ae", width: 2 }));
    else if (mark.style !== "bookmark") group.append(Overlayer.highlight(list, { color: COLORS[mark.style] }));
    const last = list.at(-1);
    if (mark.note && last) {
      const dot = page.createElementNS("http://www.w3.org/2000/svg", "circle");
      dot.setAttribute("cx", String(last.right + 1));
      dot.setAttribute("cy", String(last.top + 3));
      dot.setAttribute("r", "3.5");
      dot.setAttribute("fill", "#0550ae");
      group.append(dot);
    }
    return group;
  };

  const contentsOf = (items: TocItem[], depth: number, out: TocEntry[]) => {
    for (const item of items) {
      if (out.length >= MAX_TOC) break;
      const label = item.label?.trim();
      if (label && item.href) out.push({ label: label.slice(0, 300), target: item.href, depth: Math.min(depth, 8) });
      contentsOf(item.subitems ?? [], depth + 1, out);
    }
    return out;
  };

  const open = async (command: Command<"open">) => {
    bookId = command.bookId;
    readOnly = command.readOnly;
    const response = await view.fetch(command.url);
    if (!response.ok) throw new Error("book not served");
    const file = new File([await response.blob()], "livro.epub", { type: "application/epub+zip" });
    const book = document.createElement("foliate-view") as View;
    stage.append(book);
    reader = book;
    book.addEventListener("load", ((event: CustomEvent<{ doc: Document; index: number }>) =>
      onLoad(event.detail.doc, event.detail.index)) as EventListener);
    book.addEventListener("create-overlay", () => {
      for (const mark of marks.values()) void addOverlay(book, mark);
    });
    book.addEventListener("draw-annotation", ((
      event: CustomEvent<{ draw: (f: typeof draw, o: { mark: Mark }) => void; annotation: { value: string } }>,
    ) => {
      const mark = [...marks.values()].find((m) => m.cfi === event.detail.annotation.value && m.style !== "bookmark");
      if (mark) event.detail.draw(draw, { mark });
    }) as EventListener);
    book.addEventListener("show-annotation", ((event: CustomEvent<{ value: string; index: number; range: Range }>) => {
      const { index } = event.detail;
      const doc = book.renderer.getContents().find((one) => one.index === index)?.doc;
      if (doc?.getSelection()?.isCollapsed === false) return onSelection(doc, index);
      const mark = [...marks.values()].find((m) => m.cfi === event.detail.value && m.style !== "bookmark");
      if (!mark || readOnly) return;
      target = { kind: "mark", id: mark.id, cfi: mark.cfi };
      toolbar.show(around(event.detail.range), true);
    }) as EventListener);
    book.addEventListener("external-link", ((event: CustomEvent<{ href_: string }>) => {
      event.preventDefault();
      send({ type: "external", bookId, url: event.detail.href_.replace(/^externo:/, "") });
    }) as EventListener);
    book.addEventListener("link", ((event: CustomEvent<{ href: string }>) => {
      event.preventDefault();
      void move(() => book.goTo(event.detail.href));
    }) as EventListener);
    await book.open(file);
    if (!weakened.has("sanitize")) {
      book.book.transformTarget.addEventListener("data", ((event: CustomEvent<{ data: unknown; type: string }>) => {
        const detail = event.detail;
        detail.data = Promise.resolve(detail.data).then((data) => sanitizeResource(data, String(detail.type)));
      }) as EventListener);
    }
    const renderer = book.renderer;
    renderer.setAttribute("max-column-count", "1");
    renderer.setAttribute("gap", "5%");
    textSize = command.textSize;
    layout = command.layout;
    applyLayout(book);
    watchScroll(book);
    renderer.addEventListener("relocate", ((event: CustomEvent<{ reason: string }>) =>
      report(event.detail.reason)) as EventListener);
    await book.init(
      command.position ? { lastLocation: command.position, showTextStart: false } : { showTextStart: false },
    );
    send({ type: "opened", bookId, toc: contentsOf(book.book.toc ?? [], 0, []) });
  };

  const goTo = async (book: View, command: Command<"goTo">) => {
    hide();
    quiet = [...marks.values()].some((mark) => mark.cfi === command.target);
    await move(async () => {
      if (!command.select) {
        await book.goTo(command.target);
        return;
      }
      const resolved = book.resolveNavigation(command.target);
      if (resolved) await book.renderer.goTo({ ...resolved, select: true });
    });
  };

  const runSearch = async (book: View, command: Command<"search">) => {
    const mine = ++search;
    const current = () => mine === search && book === reader;
    const { sequence } = command;
    let total = 0;
    let reported = 0;
    for await (const result of book.search({ query: command.query })) {
      if (!current()) return;
      if (result === "done") break;
      if ("progress" in result) {
        const percent = Math.floor(result.progress * 100);
        if (percent >= reported + 5) {
          reported = percent;
          send({ type: "searchProgress", bookId, sequence, percent });
        }
      } else {
        const hits = result.subitems.slice(0, MAX_HITS - total).map(({ cfi, excerpt }) => ({
          cfi,
          before: excerpt.pre,
          found: excerpt.match,
          after: excerpt.post,
        }));
        total += hits.length;
        send({ type: "searchResults", bookId, sequence, chapter: result.label.trim().slice(0, 300), hits });
        if (total >= MAX_HITS) break;
      }
    }
    if (current()) send({ type: "searchDone", bookId, sequence, truncated: total >= MAX_HITS });
  };

  const resolveText = async (book: View, cfi: string) => {
    try {
      const { index, anchor } = book.resolveCFI(cfi);
      return anchor(await documentOf(book, index)).toString();
    } catch {
      return null;
    }
  };

  const run = async (command: ReaderCommand) => {
    if (command.type === "open") {
      try {
        await open(command);
      } catch {
        send({ type: "openFailed", bookId: command.bookId });
      }
      return;
    }
    const book = reader;
    if (!book || command.bookId !== bookId) return;
    switch (command.type) {
      case "check": {
        const checked = [];
        for (const { id, cfi } of command.marks) checked.push({ id, text: await resolveText(book, cfi) });
        send({ type: "checked", bookId, marks: checked });
        break;
      }
      case "sectionTexts": {
        const texts = [];
        for (let index = 0; index < book.book.sections.length; index++) {
          const found = await documentOf(book, index).catch(() => null);
          texts.push(found ? bodyText(found).text : "");
        }
        send({ type: "sections", bookId, texts });
        break;
      }
      case "locate": {
        const found = await documentOf(book, command.section).catch(() => null);
        const range = found ? rangeAt(found, command.start, command.end) : null;
        const cfi = range ? book.getCFI(command.section, range) : null;
        send({ type: "located", bookId, id: command.id, cfi });
        break;
      }
      case "showMarks": {
        for (const mark of marks.values()) await addOverlay(book, mark, true);
        marks = new Map(command.marks.map((mark) => [mark.id, mark]));
        for (const mark of marks.values()) await addOverlay(book, mark);
        const ids = [...command.marks].sort((a, b) => compare(a.cfi, b.cfi)).map((mark) => mark.id);
        send({ type: "ordered", bookId, ids });
        report("marks");
        break;
      }
      case "goTo":
        await goTo(book, command);
        break;
      case "turn":
        turn(command.forward);
        break;
      case "setTextSize":
        hide();
        textSize = command.percent;
        keepPlace(() => applyLayout(book));
        break;
      case "setLayout":
        layout = command.layout;
        keepPlace(() => applyLayout(book));
        break;
      case "search":
        await runSearch(book, command);
        break;
      case "cancelSearch":
        search++;
        break;
      case "clearSearch":
        search++;
        book.clearSearch();
        break;
      case "focus":
        book.renderer.getContents()[0]?.doc.defaultView?.focus();
        break;
    }
  };

  view.addEventListener("message", (event: MessageEvent<ReaderCommand>) => {
    if (event.source !== view.parent || event.origin !== hostOrigin) return;
    void run(event.data);
  });
  page.addEventListener("keydown", onKey);
  page.documentElement.addEventListener("mouseleave", reportNow);
  view.addEventListener("resize", () => {
    held ??= place;
    view.clearTimeout(resizing);
    resizing = view.setTimeout(restore, 120);
  });
  page.addEventListener("wheel", onWheel, { passive: false });
  if (page.body.dataset.contextMenu === "off") view.addEventListener("contextmenu", (event) => event.preventDefault());
  send({ type: "ready" });
}
