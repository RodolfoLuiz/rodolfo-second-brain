import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { type ChangeDesc, EditorState, Prec } from "@codemirror/state";
import { EditorView, keymap, type ViewUpdate } from "@codemirror/view";
import { editorLook, setMissingLinks, wikilinkAt } from "./editor-extensions.ts";
import { SHA256 } from "./links.ts";
import type { HostMessage, ImageMimeType, IslandMessage, ViewMode } from "./messages.ts";
import { createPreviewRenderer } from "./preview.ts";

export const SAVE_DEBOUNCE_MS = 500;
export const SAVE_MAX_WAIT_MS = 1500;

const IMAGE_TYPES: readonly string[] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

export interface MountOptions {
  send: (message: IslandMessage) => void;
  attachmentBaseUrl: string;
  nonce?: string | undefined;
}

export interface Editor {
  receive: (message: HostMessage) => void;
  destroy: () => void;
}

interface Anchor {
  from: number;
  to: number;
}

function mapAnchor({ from, to }: Anchor, changes: ChangeDesc): Anchor {
  if (from === to) {
    const position = changes.mapPos(from, -1);
    return { from: position, to: position };
  }
  const start = changes.mapPos(from, 1);
  return { from: start, to: Math.max(start, changes.mapPos(to, -1)) };
}

function toBase64(bytes: Uint8Array): string {
  let binary = "";
  for (let at = 0; at < bytes.length; at += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(at, at + 0x8000));
  }
  return btoa(binary);
}

function imagesIn(data: DataTransfer | null): File[] {
  return [...(data?.files ?? [])].filter((file) => IMAGE_TYPES.includes(file.type));
}

export function mountEditor(parent: HTMLElement, { send, attachmentBaseUrl, nonce }: MountOptions): Editor {
  const page = parent.ownerDocument;
  const renderPreview = createPreviewRenderer(page.defaultView as Window & typeof globalThis);
  const root = page.createElement("div");
  const source = page.createElement("div");
  const preview = page.createElement("div");
  root.className = "sb-island";
  source.className = "sb-source";
  preview.className = "sb-preview";
  preview.tabIndex = 0;
  preview.setAttribute("role", "document");
  preview.setAttribute("aria-label", "Visualização da nota");
  preview.hidden = true;
  root.append(source, preview);
  parent.append(root);

  let documentId: string | null = null;
  let mode: ViewMode = "edit";
  let missing: readonly string[] = [];
  let unsent = false;
  let idleTimer: ReturnType<typeof setTimeout> | undefined;
  let maxTimer: ReturnType<typeof setTimeout> | undefined;
  let imageSequence = 0;
  const pendingImages = new Map<string, Anchor>();
  let waitingFlushes: string[] = [];

  function emitChange(): void {
    clearTimeout(idleTimer);
    clearTimeout(maxTimer);
    maxTimer = undefined;
    if (!unsent || documentId === null) return;
    unsent = false;
    send({ type: "change", documentId, text: view.state.doc.toString() });
  }

  function scheduleChange(): void {
    unsent = true;
    clearTimeout(idleTimer);
    idleTimer = setTimeout(emitChange, SAVE_DEBOUNCE_MS);
    maxTimer ??= setTimeout(emitChange, SAVE_MAX_WAIT_MS);
  }

  function finishFlushes(): void {
    const requests = waitingFlushes;
    waitingFlushes = [];
    emitChange();
    for (const requestId of requests) send({ type: "flushed", requestId, documentId });
  }

  function releaseFlushes(): void {
    if (pendingImages.size === 0 && waitingFlushes.length > 0) finishFlushes();
  }

  function settleImage(requestId: string): void {
    pendingImages.delete(requestId);
    releaseFlushes();
  }

  function renderIfPreviewing(): void {
    if (mode !== "preview") return;
    preview.replaceChildren(
      renderPreview(view.state.doc.toString(), { attachmentBaseUrl, missingLinks: new Set(missing) }),
    );
  }

  function onUpdate(update: ViewUpdate): void {
    if (!update.docChanged) return;
    for (const [requestId, anchor] of pendingImages) pendingImages.set(requestId, mapAnchor(anchor, update.changes));
    scheduleChange();
  }

  function openLink(title: string): void {
    if (documentId !== null) send({ type: "openLink", documentId, title });
  }

  async function storeImage(file: File, anchor: Anchor): Promise<void> {
    const owner = documentId;
    if (owner === null) return;
    const requestId = `image-${++imageSequence}`;
    pendingImages.set(requestId, anchor);
    try {
      const dataBase64 = toBase64(new Uint8Array(await file.arrayBuffer()));
      if (!pendingImages.has(requestId)) return;
      const mimeType = file.type as ImageMimeType;
      send({ type: "storeImage", documentId: owner, requestId, fileName: file.name, mimeType, dataBase64 });
    } catch {
      settleImage(requestId);
    }
  }

  function insertImage(requestId: string, sha256: string): void {
    const anchor = pendingImages.get(requestId);
    if (!anchor) return;
    pendingImages.delete(requestId);
    if (SHA256.test(sha256)) {
      const insert = `![](attachment:${sha256})`;
      const { from, to } = anchor;
      const cursor = view.state.selection.main;
      view.dispatch({
        changes: { from, to, insert },
        ...(cursor.empty && cursor.head === from ? { selection: { anchor: from + insert.length } } : {}),
        userEvent: "input.paste",
      });
      const after = from + insert.length;
      for (const [other, waiting] of pendingImages) {
        if (waiting.from === from && waiting.to === from) pendingImages.set(other, { from: after, to: after });
      }
      renderIfPreviewing();
    }
    releaseFlushes();
  }

  function createState(text: string, editable: boolean): EditorState {
    return EditorState.create({
      doc: text,
      extensions: [
        history(),
        Prec.high(
          keymap.of([
            {
              key: "Mod-Enter",
              run: (editorView) => {
                const link = wikilinkAt(editorView.state, editorView.state.selection.main.head);
                if (link) openLink(link.title);
                return link !== undefined;
              },
            },
          ]),
        ),
        keymap.of([...defaultKeymap, ...historyKeymap]),
        editorLook,
        nonce ? EditorView.cspNonce.of(nonce) : [],
        EditorState.readOnly.of(!editable),
        EditorView.editable.of(editable),
        EditorView.contentAttributes.of({ "aria-label": "Texto da nota", spellcheck: "true" }),
        EditorView.updateListener.of(onUpdate),
        EditorView.domEventHandlers({
          paste: (event, editorView) => {
            const images = imagesIn(event.clipboardData);
            if (images.length === 0 || event.clipboardData?.getData("text/plain")) return false;
            event.preventDefault();
            const { from, to } = editorView.state.selection.main;
            for (const image of images) void storeImage(image, { from, to });
            return true;
          },
          drop: (event, editorView) => {
            if (!event.dataTransfer?.files.length) return false;
            event.preventDefault();
            const position =
              editorView.posAtCoords({ x: event.clientX, y: event.clientY }) ?? editorView.state.selection.main.head;
            for (const image of imagesIn(event.dataTransfer)) void storeImage(image, { from: position, to: position });
            return true;
          },
          mousedown: (event) => {
            if (!(event.ctrlKey || event.metaKey) || event.button !== 0) return false;
            const title = (event.target as Element).closest?.("[data-wikilink]")?.getAttribute("data-wikilink");
            if (!title) return false;
            event.preventDefault();
            openLink(title);
            return true;
          },
        }),
      ],
    });
  }

  const view = new EditorView({ state: createState("", false), parent: source });

  function activate(event: Event): void {
    const link = (event.target as Element).closest?.("[data-wikilink], [data-external]");
    if (!link || documentId === null) return;
    event.preventDefault();
    const title = link.getAttribute("data-wikilink");
    if (title !== null) openLink(title);
    else send({ type: "openExternal", documentId, url: link.getAttribute("data-external") ?? "" });
  }

  preview.addEventListener("click", activate);
  preview.addEventListener("keydown", (event) => {
    if (event.key === "Enter") activate(event);
  });
  for (const type of ["dragover", "drop"]) {
    root.addEventListener(type, (event) => {
      const files = (event as DragEvent).dataTransfer?.types.includes("Files");
      if (files || preview.contains(event.target as Node)) event.preventDefault();
    });
  }

  function focus(): void {
    if (mode === "preview") preview.focus();
    else view.focus();
  }

  function receive(message: HostMessage): void {
    switch (message.type) {
      case "setDocument": {
        emitChange();
        pendingImages.clear();
        finishFlushes();
        documentId = message.documentId;
        missing = message.missingLinks;
        view.setState(createState(message.text, true));
        view.dispatch({ effects: setMissingLinks.of(missing) });
        preview.scrollTop = 0;
        renderIfPreviewing();
        break;
      }
      case "setMissingLinks": {
        if (message.documentId !== documentId) break;
        missing = message.titles;
        view.dispatch({ effects: setMissingLinks.of(missing) });
        renderIfPreviewing();
        break;
      }
      case "setMode": {
        mode = message.mode;
        source.hidden = mode === "preview";
        preview.hidden = mode === "edit";
        renderIfPreviewing();
        focus();
        break;
      }
      case "insertText": {
        if (message.documentId !== documentId) break;
        view.dispatch({ ...view.state.replaceSelection(message.text), scrollIntoView: true, userEvent: "input" });
        renderIfPreviewing();
        break;
      }
      case "imageStored": {
        if (message.documentId === documentId) insertImage(message.requestId, message.sha256);
        break;
      }
      case "imageFailed": {
        if (message.documentId === documentId) settleImage(message.requestId);
        break;
      }
      case "flush": {
        waitingFlushes.push(message.requestId);
        releaseFlushes();
        break;
      }
      case "focus": {
        focus();
        break;
      }
    }
  }

  return {
    receive,
    destroy: () => {
      emitChange();
      pendingImages.clear();
      view.destroy();
      root.remove();
    },
  };
}
