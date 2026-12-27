import assert from "node:assert/strict";
import { describe, it, mock } from "node:test";
import { BASE, clipboardEvent, mount, SHA, settle } from "./harness.ts";

const changes = (sent: { type: string }[]) => sent.filter((message) => message.type === "change");

function withClock(run: () => void): void {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    run();
  } finally {
    mock.timers.reset();
  }
}

describe("salvamento automático", () => {
  it("Reabrir o app: a última edição é enviada em até 2 segundos", () => {
    withClock(() => {
      const { open, type, sent } = mount();
      open("");
      type("olá");
      mock.timers.tick(499);
      assert.equal(sent.length, 0);
      mock.timers.tick(1);
      assert.deepEqual(sent, [{ type: "change", documentId: "note-a", text: "olá" }]);
    });
  });

  it("digitação contínua não adia o envio além do limite", () => {
    withClock(() => {
      const { open, type, sent } = mount();
      open("");
      for (let step = 0; step < 10; step++) {
        type("x");
        mock.timers.tick(300);
      }
      assert.equal(changes(sent).length, 2);
      mock.timers.tick(2000);
      assert.deepEqual(sent.at(-1), { type: "change", documentId: "note-a", text: "x".repeat(10) });
    });
  });

  it("trocar o documento não conta como edição e preserva o texto original", () => {
    withClock(() => {
      const { open, sent, editor, view } = mount();
      open("linha 1\n\n$x^2$  ");
      open("outra", "note-b");
      editor.receive({ type: "flush", requestId: "f1" });
      mock.timers.tick(5000);
      assert.deepEqual(
        sent.filter((message) => message.type === "change"),
        [],
      );
      assert.equal(view.state.doc.toString(), "outra");
    });
  });

  it("evento atrasado nunca leva texto para a nota errada", () => {
    withClock(() => {
      const { open, type, sent } = mount();
      open("");
      type("da nota a");
      open("da nota b", "note-b");
      mock.timers.tick(5000);
      assert.deepEqual(
        sent.filter((message) => message.type === "change"),
        [{ type: "change", documentId: "note-a", text: "da nota a" }],
      );
    });
  });

  it("flush envia o texto pendente e confirma, uma única vez", () => {
    withClock(() => {
      const { open, type, sent, editor } = mount();
      open("");
      type("abc");
      editor.receive({ type: "flush", requestId: "f1" });
      mock.timers.tick(5000);
      assert.deepEqual(sent, [
        { type: "change", documentId: "note-a", text: "abc" },
        { type: "flushed", requestId: "f1", documentId: "note-a" },
      ]);
    });
  });

  it("destroy envia o texto pendente e remove o editor", () => {
    const { open, type, sent, editor, parent } = mount();
    open("");
    type("fim");
    editor.destroy();
    assert.deepEqual(sent, [{ type: "change", documentId: "note-a", text: "fim" }]);
    assert.equal(parent.childElementCount, 0);
  });

  it("desfazer não traz o texto da nota anterior", () => {
    const { open, type, view, content, key } = mount();
    open("");
    type("segredo da nota a");
    open("nota b", "note-b");
    key(content, { key: "z", code: "KeyZ", keyCode: 90, ctrlKey: true });
    assert.equal(view.state.doc.toString(), "nota b");
  });
});

describe("comandos do host", () => {
  it("sem documento o editor é somente leitura", () => {
    const { view, content } = mount();
    assert.equal(view.state.readOnly, true);
    assert.equal(content.getAttribute("contenteditable"), "false");
  });

  it("insertText insere no cursor, avisa a mudança e ignora outro documento", () => {
    withClock(() => {
      const { open, view, editor, sent } = mount();
      open("ab");
      view.dispatch({ selection: { anchor: 1 } });
      editor.receive({ type: "insertText", documentId: "outra", text: "Z" });
      editor.receive({ type: "insertText", documentId: "note-a", text: "X" });
      mock.timers.tick(500);
      assert.deepEqual(sent, [{ type: "change", documentId: "note-a", text: "aXb" }]);
    });
  });

  it("focus leva o foco ao editor ou à visualização", () => {
    const { open, editor, content, preview } = mount();
    open("x");
    editor.receive({ type: "focus" });
    assert.equal(document.activeElement, content);
    editor.receive({ type: "setMode", mode: "preview" });
    editor.receive({ type: "focus" });
    assert.equal(document.activeElement, preview);
  });

  it("Tab não é capturado pelo editor", () => {
    const { open, content, key, view } = mount();
    open("x");
    assert.equal(key(content, { key: "Tab", code: "Tab", keyCode: 9 }), true);
    assert.equal(key(content, { key: "Tab", code: "Tab", keyCode: 9, shiftKey: true }), true);
    assert.equal(view.state.doc.toString(), "x");
  });

  it("usa o nonce do host nos estilos injetados", () => {
    const { open } = mount({ nonce: "abc123" });
    open("x");
    assert.ok([...document.querySelectorAll("style")].some((style) => style.nonce === "abc123"));
  });

  it("textos da interface em português", () => {
    const { content, preview } = mount();
    assert.equal(content.getAttribute("aria-label"), "Texto da nota");
    assert.equal(preview.getAttribute("aria-label"), "Visualização da nota");
  });
});

describe("imagens em notas", () => {
  const png = { type: "image/png", bytes: [137, 80, 78, 71] };

  it("Colar uma imagem: envia bytes e tipo e só insere depois da resposta", async () => {
    const { open, view, content, sent, editor, preview } = mount();
    open("antes depois");
    view.dispatch({ selection: { anchor: 6 } });
    const event = clipboardEvent("paste", [png]);
    content.dispatchEvent(event);
    await settle();
    assert.equal(event.defaultPrevented, true);
    assert.deepEqual(sent, [
      {
        type: "storeImage",
        documentId: "note-a",
        requestId: "image-1",
        fileName: "image.png",
        mimeType: "image/png",
        dataBase64: "iVBORw==",
      },
    ]);
    assert.equal(view.state.doc.toString(), "antes depois");
    editor.receive({ type: "imageStored", documentId: "note-a", requestId: "image-1", sha256: SHA });
    assert.equal(view.state.doc.toString(), `antes ![](attachment:${SHA})depois`);
    assert.equal(view.state.selection.main.head, view.state.doc.toString().indexOf("depois"));
    editor.receive({ type: "setMode", mode: "preview" });
    assert.equal(preview.querySelector("img")?.getAttribute("src"), BASE + SHA);
  });

  it("texto digitado enquanto o host grava fica depois da imagem", async () => {
    const { open, view, content, editor, type } = mount();
    open("");
    content.dispatchEvent(clipboardEvent("paste", [png, png]));
    await settle();
    type("!");
    editor.receive({ type: "imageStored", documentId: "note-a", requestId: "image-1", sha256: SHA });
    editor.receive({ type: "imageStored", documentId: "note-a", requestId: "image-2", sha256: "b".repeat(64) });
    assert.equal(view.state.doc.toString(), `![](attachment:${SHA})![](attachment:${"b".repeat(64)})!`);
  });

  it("flush espera as imagens pendentes", async () => {
    const { open, content, editor, sent } = mount();
    open("");
    content.dispatchEvent(clipboardEvent("paste", [png]));
    editor.receive({ type: "flush", requestId: "f1" });
    await settle();
    assert.deepEqual(
      sent.map((message) => message.type),
      ["storeImage"],
    );
    editor.receive({ type: "imageStored", documentId: "note-a", requestId: "image-1", sha256: SHA });
    assert.deepEqual(
      sent.map((message) => message.type),
      ["storeImage", "change", "flushed"],
    );
  });

  it("falha do host não insere nada e libera o flush", async () => {
    const { open, content, editor, sent, view } = mount();
    open("t");
    content.dispatchEvent(clipboardEvent("paste", [png]));
    await settle();
    editor.receive({ type: "flush", requestId: "f1" });
    editor.receive({ type: "imageFailed", documentId: "note-a", requestId: "image-1" });
    assert.equal(view.state.doc.toString(), "t");
    assert.deepEqual(sent.at(-1), { type: "flushed", requestId: "f1", documentId: "note-a" });
  });

  it("resposta atrasada não altera outra nota", async () => {
    const { open, content, editor, view } = mount();
    open("a");
    content.dispatchEvent(clipboardEvent("paste", [png]));
    await settle();
    open("b", "note-b");
    editor.receive({ type: "imageStored", documentId: "note-a", requestId: "image-1", sha256: SHA });
    assert.equal(view.state.doc.toString(), "b");
  });

  it("soltar uma imagem usa o mesmo fluxo", async () => {
    const { open, content, sent } = mount();
    open("x");
    const event = clipboardEvent("drop", [png]);
    content.dispatchEvent(event);
    await settle();
    assert.equal(event.defaultPrevented, true);
    assert.equal(sent[0]?.type, "storeImage");
  });

  it("arquivo que não é imagem suportada não navega nem é enviado", async () => {
    const { open, content, sent } = mount();
    open("x");
    const event = clipboardEvent("drop", [{ type: "image/svg+xml", bytes: [60] }]);
    content.dispatchEvent(event);
    await settle();
    assert.equal(event.defaultPrevented, true);
    assert.deepEqual(sent, []);
  });

  it("colar texto que acompanha uma imagem mantém o texto", async () => {
    const { open, content, sent } = mount();
    open("");
    content.dispatchEvent(clipboardEvent("paste", [png], "célula"));
    await settle();
    assert.equal(
      sent.some((message) => message.type === "storeImage"),
      false,
    );
  });

  it("sha256 inválido do host não é inserido", async () => {
    const { open, content, editor, view } = mount();
    open("t");
    content.dispatchEvent(clipboardEvent("paste", [png]));
    await settle();
    editor.receive({ type: "imageStored", documentId: "note-a", requestId: "image-1", sha256: "x)<script>" });
    assert.equal(view.state.doc.toString(), "t");
  });
});

describe("ligações entre notas", () => {
  const open_link = { type: "openLink", documentId: "note-a", title: "B" };

  it("Seguir uma ligação: Ctrl+Enter no editor", () => {
    const { open, view, content, key, sent } = mount();
    open("ver [[B]] aqui");
    view.dispatch({ selection: { anchor: 6 } });
    key(content, { key: "Enter", code: "Enter", keyCode: 13, ctrlKey: true });
    assert.deepEqual(sent, [open_link]);
    assert.equal(view.state.doc.toString(), "ver [[B]] aqui");
  });

  it("Seguir uma ligação: Ctrl+clique no editor, clique simples só posiciona", () => {
    const { open, content, sent } = mount();
    open("ver [[B]]");
    const link = content.querySelector("[data-wikilink]") as HTMLElement;
    link.dispatchEvent(new window.MouseEvent("mousedown", { bubbles: true, cancelable: true }));
    assert.deepEqual(sent, []);
    link.dispatchEvent(new window.MouseEvent("mousedown", { bubbles: true, cancelable: true, ctrlKey: true }));
    assert.deepEqual(sent, [open_link]);
  });

  it("Seguir uma ligação: clique e Enter na visualização", () => {
    const { show, key, sent } = mount();
    const link = show("ver [[B]]").querySelector("[data-wikilink]") as HTMLElement;
    assert.equal(link.getAttribute("tabindex"), "0");
    link.click();
    key(link, { key: "Enter" });
    assert.deepEqual(sent, [open_link, open_link]);
  });

  it("Ligação para outro espaço: aparece como não encontrada", () => {
    const { open, content, editor, preview } = mount();
    open("[[B]] [[C]]", "note-a", ["C"]);
    assert.deepEqual(
      [...content.querySelectorAll(".sb-missing")].map((link) => link.textContent),
      ["[[C]]"],
    );
    editor.receive({ type: "setMode", mode: "preview" });
    assert.equal(preview.querySelector(".sb-missing")?.textContent, "C");
    editor.receive({ type: "setMissingLinks", documentId: "note-a", titles: [] });
    assert.equal(preview.querySelector(".sb-missing"), null);
    assert.equal(content.querySelector(".sb-missing"), null);
  });

  it("ligação com apelido abre o título e mostra o apelido, inclusive em tabela", () => {
    const { show, sent, open, content } = mount();
    const preview = show("[[B|outro nome]]\n\n| x |\n|-|\n| [[B\\|na tabela]] |\n");
    const links = [...preview.querySelectorAll<HTMLElement>("[data-wikilink]")];
    assert.deepEqual(
      links.map((link) => [link.dataset.wikilink, link.textContent]),
      [
        ["B", "outro nome"],
        ["B", "na tabela"],
      ],
    );
    links[0]?.click();
    assert.deepEqual(sent, [open_link]);
    open("[[B|apelido]]");
    assert.equal(content.querySelector("[data-wikilink]")?.getAttribute("data-wikilink"), "B");
  });

  it("título não encontrado casa sem diferenciar maiúsculas e espaços", () => {
    const { show, content } = mount();
    const preview = show("[[Regressão  Linear]]", ["regressão linear"]);
    assert.ok(preview.querySelector(".sb-missing"));
    assert.ok(content.querySelector(".sb-missing"));
  });

  it("colchetes escapados não são ligação", () => {
    const { open, content, editor, preview } = mount();
    open("\\[[B]]");
    assert.equal(content.querySelector("[data-wikilink]"), null);
    editor.receive({ type: "setMode", mode: "preview" });
    assert.equal(preview.querySelector("[data-wikilink]"), null);
  });

  it("colchetes dentro de código não são ligação", () => {
    const { open, content, editor, preview } = mount();
    open("`[[B]]`\n\n```\n[[C]]\n```\n");
    assert.equal(content.querySelector("[data-wikilink]"), null);
    editor.receive({ type: "setMode", mode: "preview" });
    assert.equal(preview.querySelector("[data-wikilink]"), null);
  });

  it("link externo na visualização vira mensagem ao host", () => {
    const { show, sent } = mount();
    const link = show("[site](https://example.com/a?b=1)").querySelector("[data-external]") as HTMLElement;
    assert.equal(link.hasAttribute("href"), false);
    link.click();
    assert.deepEqual(sent, [{ type: "openExternal", documentId: "note-a", url: "https://example.com/a?b=1" }]);
  });
});
