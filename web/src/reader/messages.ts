export type MarkStyle = "yellow" | "green" | "blue" | "pink" | "underline" | "bookmark";
export type MarkAction = Exclude<MarkStyle, "bookmark"> | "note" | "remove";

export interface Anchor {
  cfi: string;
  quote: string;
  before: string;
  after: string;
  chapter: string;
}

export interface Mark {
  id: string;
  cfi: string;
  style: MarkStyle;
  note: boolean;
}

export interface TocEntry {
  label: string;
  target: string;
  depth: number;
}

export interface Hit {
  cfi: string;
  before: string;
  found: string;
  after: string;
}

export interface Layout {
  scrolled: boolean;
  width: number;
  spacing: number;
}

export type ReaderCommand =
  | {
      type: "open";
      bookId: string;
      url: string;
      position: string | null;
      textSize: number;
      layout: Layout;
      readOnly: boolean;
    }
  | { type: "check"; bookId: string; marks: { id: string; cfi: string }[] }
  | { type: "sectionTexts"; bookId: string }
  | { type: "locate"; bookId: string; id: string; section: number; start: number; end: number }
  | { type: "showMarks"; bookId: string; marks: Mark[] }
  | { type: "goTo"; bookId: string; target: string; select: boolean }
  | { type: "turn"; bookId: string; forward: boolean }
  | { type: "setTextSize"; bookId: string; percent: number }
  | { type: "setLayout"; bookId: string; layout: Layout }
  | { type: "search"; bookId: string; query: string; sequence: number }
  | { type: "cancelSearch"; bookId: string }
  | { type: "clearSearch"; bookId: string }
  | { type: "focus"; bookId: string };

export type ReaderMessage =
  | { type: "ready" }
  | { type: "opened"; bookId: string; toc: TocEntry[] }
  | { type: "openFailed"; bookId: string }
  | { type: "relocated"; bookId: string; page: Anchor; fraction: number; moved: boolean; bookmarks: string[] }
  | { type: "checked"; bookId: string; marks: { id: string; text: string | null }[] }
  | { type: "sections"; bookId: string; texts: string[] }
  | { type: "located"; bookId: string; id: string; cfi: string | null }
  | { type: "ordered"; bookId: string; ids: string[] }
  | { type: "mark"; bookId: string; anchor: Anchor; style: Exclude<MarkStyle, "bookmark">; note: boolean }
  | { type: "markCommand"; bookId: string; id: string; action: MarkAction }
  | { type: "searchResults"; bookId: string; sequence: number; chapter: string; hits: Hit[] }
  | { type: "searchProgress"; bookId: string; sequence: number; percent: number }
  | { type: "searchDone"; bookId: string; sequence: number; truncated: boolean }
  | { type: "external"; bookId: string; url: string }
  | { type: "key"; key: string; ctrl: boolean; shift: boolean };
