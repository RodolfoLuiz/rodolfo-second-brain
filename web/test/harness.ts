import type { MountOptions } from "../src/island.ts";
import type { IslandMessage } from "../src/messages.ts";
import { dom } from "./dom.ts";

const { mountEditor } = await import("../src/island.ts");
const { EditorView } = await import("@codemirror/view");

export const SHA = "a".repeat(64);
export const BASE = "http://attachment.localhost/";

export function mount(options: Partial<MountOptions> = {}) {
  const parent = dom.window.document.body.appendChild(dom.window.document.createElement("div"));
  const sent: IslandMessage[] = [];
  const editor = mountEditor(parent, { send: (message) => sent.push(message), attachmentBaseUrl: BASE, ...options });
  const content = parent.querySelector(".cm-content") as HTMLElement;
  const view = EditorView.findFromDOM(parent.querySelector(".cm-editor") as HTMLElement);
  if (!view) throw new Error("editor not mounted");
  const preview = parent.querySelector(".sb-preview") as HTMLElement;
  const open = (text: string, documentId = "note-a", missingLinks: string[] = []) =>
    editor.receive({ type: "setDocument", documentId, text, missingLinks });
  const type = (text: string) => {
    const at = view.state.selection.main.head;
    view.dispatch({ changes: { from: at, insert: text }, selection: { anchor: at + text.length } });
  };
  const show = (text: string, missingLinks: string[] = []) => {
    open(text, "note-a", missingLinks);
    editor.receive({ type: "setMode", mode: "preview" });
    return preview;
  };
  const key = (target: Element, init: KeyboardEventInit) =>
    target.dispatchEvent(new dom.window.KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init }));
  return { parent, editor, sent, view, content, preview, open, type, show, key };
}

export function clipboardEvent(name: "paste" | "drop", files: { type: string; bytes: number[] }[], text = "") {
  const data = {
    files: files.map(({ type, bytes }) => ({
      type,
      name: "image.png",
      arrayBuffer: async () => new Uint8Array(bytes).buffer,
    })),
    types: ["Files"],
    getData: (kind: string) => (kind === "text/plain" ? text : ""),
  };
  const event = new dom.window.Event(name, { bubbles: true, cancelable: true });
  Object.defineProperty(event, name === "paste" ? "clipboardData" : "dataTransfer", { value: data });
  return event;
}

export const settle = () => new Promise((resolve) => setImmediate(resolve));
