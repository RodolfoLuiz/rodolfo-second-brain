import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, it } from "node:test";
import type { FrameCommand, FrameMessage } from "../src/messages.ts";
import { dom } from "./dom.ts";

type Kind = "string" | "number" | "boolean" | "strings" | "string|null";
type Shapes<M extends { type: string }> = {
  [T in M["type"]]: { [K in Exclude<keyof Extract<M, { type: T }>, "type">]: Kind };
};

const host: Shapes<FrameCommand> = {
  setDocument: { documentId: "string", text: "string", missingLinks: "strings" },
  setMissingLinks: { documentId: "string", titles: "strings" },
  setMode: { mode: "string" },
  insertText: { documentId: "string", text: "string" },
  imageStored: { documentId: "string", requestId: "string", sha256: "string" },
  imageFailed: { documentId: "string", requestId: "string" },
  flush: { requestId: "string" },
  focus: {},
  setTextSize: { pixels: "number" },
  showCard: { question: "string", answer: "string|null" },
  showDraft: { sides: "strings" },
  hideCard: {},
};

const frame: Shapes<FrameMessage> = {
  ready: {},
  change: { documentId: "string", text: "string" },
  flushed: { requestId: "string", documentId: "string|null" },
  storeImage: {
    documentId: "string",
    requestId: "string",
    fileName: "string",
    mimeType: "string",
    dataBase64: "string",
  },
  openLink: { documentId: "string", title: "string" },
  openExternal: { documentId: "string", url: "string" },
  key: { key: "string", shift: "boolean" },
  cardKey: { key: "string" },
  presence: { active: "boolean" },
};

function matches(value: unknown, kind: Kind): boolean {
  if (kind === "strings") return Array.isArray(value) && value.every((item) => typeof item === "string");
  if (kind === "string|null") return value === null || typeof value === "string";
  return typeof value === kind;
}

const examples: Record<"host" | "frame", Record<string, unknown>[]> = JSON.parse(
  readFileSync(new URL("fixtures/messages.json", import.meta.url), "utf8"),
);

describe("mensagens entre a janela e a ilha", () => {
  for (const [side, shapes] of [
    ["host", host],
    ["frame", frame],
  ] as const) {
    it(`os exemplos de ${side} cobrem todos os tipos e campos`, () => {
      const table: Record<string, Record<string, Kind>> = shapes;
      const seen = new Set<string>();
      for (const { type, ...fields } of examples[side]) {
        const shape = table[String(type)];
        assert.ok(shape, `tipo desconhecido: ${type}`);
        assert.deepEqual(Object.keys(fields).sort(), Object.keys(shape).sort(), String(type));
        for (const [name, kind] of Object.entries(shape)) assert.ok(matches(fields[name], kind), `${type}.${name}`);
        seen.add(String(type));
      }
      assert.deepEqual([...seen].sort(), Object.keys(table).sort());
    });
  }

  it("a moldura só aceita a janela do app e repassa os atalhos", async () => {
    const { startFrame } = await import("../src/frame.ts");
    const view = dom.window as unknown as Window;
    const sent: FrameMessage[] = [];
    const received: string[] = [];
    Object.defineProperty(view, "parent", {
      configurable: true,
      value: { postMessage: (message: FrameMessage) => sent.push(message) },
    });
    view.document.body.dataset.hostOrigin = "http://app.test";
    view.document.body.dataset.contextMenu = "off";
    startFrame(view, () => ({ receive: (message) => received.push(message.type), destroy: () => {} }));
    const deliver = (origin: string, source: unknown, data: FrameCommand) => {
      const event = new dom.window.MessageEvent("message", { data, origin });
      Object.defineProperty(event, "source", { value: source });
      view.dispatchEvent(event);
    };
    deliver("http://outro.test", view.parent, { type: "focus" });
    deliver("http://app.test", {}, { type: "focus" });
    deliver("http://app.test", view.parent, { type: "focus" });
    deliver("http://app.test", view.parent, { type: "setTextSize", pixels: 18 });
    for (const init of [{ key: "p", ctrlKey: true }, { key: "x", ctrlKey: true }, { key: "p" }, { key: "Escape" }]) {
      view.dispatchEvent(new dom.window.KeyboardEvent("keydown", { ...init, cancelable: true }));
    }
    const menu = new dom.window.MouseEvent("contextmenu", { cancelable: true });
    view.dispatchEvent(menu);
    assert.ok(menu.defaultPrevented);
    assert.deepEqual(received, ["focus"]);
    assert.equal(view.document.body.style.fontSize, "18px");
    assert.deepEqual(sent, [
      { type: "ready" },
      { type: "key", key: "p", shift: false },
      { type: "key", key: "escape", shift: false },
    ]);
  });
});
