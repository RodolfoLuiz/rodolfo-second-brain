import { type MountOptions, mountEditor } from "./island.ts";
import type { FrameCommand, FrameMessage } from "./messages.ts";
import { createPreviewRenderer } from "./preview.ts";

const SHORTCUT_KEYS = "12345enps";
const HOST_KEYS = new Set(["f1", "f6", "f11"]);
const CARD_KEYS = new Set([" ", "Enter", "1", "2", "3", "4", "u"]);

export function startFrame(view: Window, mount: typeof mountEditor = mountEditor): void {
  const page = view.document;
  const { hostOrigin = "", nonce } = page.body.dataset;
  const send = (message: FrameMessage) => view.parent.postMessage(message, hostOrigin);
  const options: MountOptions = { send, attachmentBaseUrl: "/anexo/", nonce };
  const parent = page.getElementById("editor") ?? page.body;
  const editor = mount(parent, options);
  const renderCard = createPreviewRenderer(view as Window & typeof globalThis);
  const card = page.createElement("div");
  card.id = "card";
  card.className = "sb-preview";
  card.tabIndex = 0;
  card.hidden = true;
  card.setAttribute("role", "document");
  parent.after(card);

  let answerable = false;
  const show = (label: string, sides: string[]) => {
    const rendered = sides.map((text) =>
      renderCard(text, { attachmentBaseUrl: options.attachmentBaseUrl, missingLinks: new Set() }),
    );
    card.replaceChildren(...rendered.flatMap((side, at) => (at ? [page.createElement("hr"), side] : [side])));
    card.setAttribute("aria-label", label);
    parent.hidden = true;
    card.hidden = false;
    card.scrollTop = 0;
  };
  const hideCard = () => {
    card.replaceChildren();
    card.hidden = true;
    parent.hidden = false;
  };

  if (page.body.dataset.contextMenu === "off") {
    view.addEventListener("contextmenu", (event) => event.preventDefault());
  }
  view.addEventListener("message", (event: MessageEvent<FrameCommand>) => {
    if (event.source !== view.parent || event.origin !== hostOrigin) return;
    const command = event.data;
    if (command.type === "setTextSize") {
      parent.style.fontSize = `${command.pixels}px`;
      card.style.fontSize = `${command.pixels}px`;
    } else if (command.type === "showCard") {
      answerable = true;
      show("Card em revisão", command.answer === null ? [command.question] : [command.question, command.answer]);
    } else if (command.type === "showDraft") {
      answerable = false;
      show("Prévia do rascunho", command.sides);
    } else if (command.type === "hideCard") hideCard();
    else editor.receive(command);
  });
  view.addEventListener("keydown", (event: KeyboardEvent) => {
    const key = event.key.toLowerCase();
    const shortcut = event.ctrlKey && !event.altKey && !event.shiftKey && SHORTCUT_KEYS.includes(key);
    const leaving = event.key === "Escape" && !event.defaultPrevented;
    const plain = !event.ctrlKey && !event.altKey && !event.metaKey && !event.repeat;
    if (!card.hidden && answerable && plain && CARD_KEYS.has(event.key)) {
      event.preventDefault();
      send({ type: "cardKey", key: event.key });
      return;
    }
    if (!shortcut && !leaving && !HOST_KEYS.has(key)) return;
    event.preventDefault();
    send({ type: "key", key, shift: event.shiftKey });
  });
  send({ type: "ready" });
}
