declare module "foliate/view.js" {
  export interface TocItem {
    label?: string;
    href?: string;
    subitems?: TocItem[];
  }

  export interface Section {
    createDocument?: () => Promise<Document>;
    linear?: string;
  }

  export interface Renderer extends HTMLElement {
    scrolled?: boolean;
    getContents(): { index: number; doc: Document; overlayer?: unknown }[];
    setStyles(styles: [string, string]): void;
    goTo(target: unknown): Promise<void>;
  }

  export class View extends HTMLElement {
    book: {
      sections: Section[];
      dir?: string;
      toc?: TocItem[];
      transformTarget: EventTarget;
    };
    renderer: Renderer;
    lastLocation: {
      cfi: string;
      range: Range;
      fraction?: number;
      tocItem?: { label?: string };
    } | null;
    open(book: Blob): Promise<void>;
    init(options: { lastLocation?: string; showTextStart: boolean }): Promise<void>;
    goTo(target: string): Promise<unknown>;
    goLeft(): Promise<void>;
    goRight(): Promise<void>;
    next(distance?: number): Promise<void>;
    prev(distance?: number): Promise<void>;
    getCFI(index: number, range?: Range): string;
    resolveCFI(cfi: string): { index: number; anchor: (document: Document) => Range };
    resolveNavigation(target: string): { index: number; anchor?: (document: Document) => Range } | undefined;
    getProgressOf(index: number, range: Range): { tocItem?: { label?: string } | null };
    addAnnotation(annotation: { value: string }, remove?: boolean): Promise<unknown>;
    search(options: {
      query: string;
    }): AsyncGenerator<
      | "done"
      | { progress: number }
      | { label: string; subitems: { cfi: string; excerpt: { pre: string; match: string; post: string } }[] }
    >;
    clearSearch(): void;
  }
}

declare module "foliate/overlayer.js" {
  export const Overlayer: {
    highlight(rects: Iterable<DOMRect>, options?: { color?: string }): SVGElement;
    underline(rects: Iterable<DOMRect>, options?: { color?: string; width?: number }): SVGElement;
  };
}

declare module "foliate/epubcfi.js" {
  export function compare(a: string, b: string): number;
}
