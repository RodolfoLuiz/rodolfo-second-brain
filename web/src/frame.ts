import { type MountOptions, mountEditor } from "./island.ts";
import type { FrameCommand, FrameMessage } from "./messages.ts";

const SHORTCUT_KEYS = "12345enps";

export function startFrame(view: Window, mount: typeof mountEditor = mountEditor): void {
  const page = view.document;
  const { hostOrigin = "", nonce } = page.body.dataset;
  const send = (message: FrameMessage) => view.parent.postMessage(message, hostOrigin);
  const options: MountOptions = { send, attachmentBaseUrl: "/anexo/", nonce };
  const parent = page.getElementById("editor") ?? page.body;
  const editor = mount(parent, options);

  if (page.body.dataset.contextMenu === "off") {
    view.addEventListener("contextmenu", (event) => event.preventDefault());
  }
  view.addEventListener("message", (event: MessageEvent<FrameCommand>) => {
    if (event.source !== view.parent || event.origin !== hostOrigin) return;
    if (event.data.type === "setTextSize") parent.style.fontSize = `${event.data.pixels}px`;
    else editor.receive(event.data);
  });
  view.addEventListener("keydown", (event: KeyboardEvent) => {
    const key = event.key.toLowerCase();
    const shortcut = event.ctrlKey && !event.altKey && !event.shiftKey && SHORTCUT_KEYS.includes(key);
    const leaving = event.key === "Escape" && !event.defaultPrevented;
    if (!shortcut && !leaving && event.key !== "F1") return;
    event.preventDefault();
    send({ type: "key", key, shift: event.shiftKey });
  });
  send({ type: "ready" });
}
