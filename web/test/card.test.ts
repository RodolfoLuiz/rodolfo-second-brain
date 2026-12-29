import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { JSDOM } from "jsdom";
import type { FrameCommand, FrameMessage } from "../src/messages.ts";
import { dom } from "./dom.ts";

describe("card na moldura", () => {
  it("mostra o card saneado no lugar do editor e repassa as teclas da sessão", async () => {
    const { startFrame } = await import("../src/frame.ts");
    const view = dom.window as unknown as Window;
    const page = view.document;
    const sent: FrameMessage[] = [];
    Object.defineProperty(view, "parent", {
      configurable: true,
      value: { postMessage: (message: FrameMessage) => sent.push(message) },
    });
    page.body.dataset.hostOrigin = "http://app.test";
    page.body.innerHTML = '<div id="editor"></div>';
    startFrame(view, () => ({ receive: () => {}, destroy: () => {} }));
    const deliver = (data: FrameCommand) => {
      const event = new dom.window.MessageEvent("message", { data, origin: "http://app.test" });
      Object.defineProperty(event, "source", { value: view.parent });
      view.dispatchEvent(event);
    };
    const press = (key: string, init: KeyboardEventInit = {}) =>
      view.dispatchEvent(new dom.window.KeyboardEvent("keydown", { key, cancelable: true, ...init }));
    const editor = page.getElementById("editor") as HTMLElement;
    const card = () => page.getElementById("card") as HTMLElement;
    sent.length = 0;

    press("3");
    assert.deepEqual(sent, []);

    const hostile = `<img src=x onerror=alert(1)> $a^2$ [[Nota]] ![f](attachment:${"a".repeat(64)})`;
    deliver({ type: "showCard", question: hostile, answer: null });
    assert.equal(editor.hidden, true);
    assert.equal(card().hidden, false);
    assert.equal(card().querySelectorAll("img").length, 1);
    assert.equal(card().querySelector("img")?.getAttribute("src"), `/anexo/${"a".repeat(64)}`);
    assert.equal(card().querySelector("[onerror]"), null);
    assert.ok(card().querySelector("math"));
    assert.ok(card().textContent?.includes("<img src=x"));
    assert.equal(card().querySelector("hr"), null);

    deliver({ type: "showCard", question: "Pergunta", answer: "Resposta" });
    assert.ok(card().querySelector("hr"));
    assert.ok(card().textContent?.includes("Pergunta"));
    assert.ok(card().textContent?.includes("Resposta"));

    for (const key of [" ", "Enter", "1", "4", "u", "x"]) press(key);
    press("1", { ctrlKey: true });
    press("2", { repeat: true });
    assert.deepEqual(sent, [
      { type: "cardKey", key: " " },
      { type: "cardKey", key: "Enter" },
      { type: "cardKey", key: "1" },
      { type: "cardKey", key: "4" },
      { type: "cardKey", key: "u" },
      { type: "key", key: "1", shift: false },
    ]);

    deliver({ type: "showDraft", sides: ["$a^2$", "```python\nprint(1)", "Verso"] });
    assert.equal(card().getAttribute("aria-label"), "Prévia do rascunho");
    assert.equal(card().querySelectorAll("hr").length, 2);
    assert.ok(card().querySelector("math"));
    assert.ok(card().querySelector("pre code"));
    assert.ok(
      [...card().querySelectorAll("p")].some((p) => p.textContent === "Verso"),
      "open fence stays in its side",
    );
    sent.length = 0;
    press(" ");
    press("3");
    assert.deepEqual(sent, [], "a preview takes no review keys");
    deliver({ type: "showCard", question: "Pergunta", answer: null });
    assert.equal(card().getAttribute("aria-label"), "Card em revisão");
    press("3");
    assert.deepEqual(sent, [{ type: "cardKey", key: "3" }]);

    deliver({ type: "hideCard" });
    assert.equal(editor.hidden, false);
    assert.equal(card().hidden, true);
    assert.equal(card().textContent, "");
    sent.length = 0;
    press("3");
    assert.deepEqual(sent, []);
  });

  it("repassa F1, F6 e F11 ao app", async () => {
    const { startFrame } = await import("../src/frame.ts");
    const view = new JSDOM('<body data-host-origin="http://app.test"></body>').window;
    const sent: FrameMessage[] = [];
    Object.defineProperty(view, "parent", { value: { postMessage: (one: FrameMessage) => sent.push(one) } });
    startFrame(view as unknown as Window, () => ({ receive: () => {}, destroy: () => {} }));
    for (const key of ["F1", "F6", "F11", "F7"]) {
      view.dispatchEvent(new view.KeyboardEvent("keydown", { key, cancelable: true }));
    }
    const keys = sent.filter((one) => one.type === "key").map((one) => one.key);
    assert.deepEqual(keys, ["f1", "f6", "f11"]);
  });
});
