import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { BASE, mount, SHA } from "./harness.ts";

const FORBIDDEN =
  "script, iframe, frame, object, embed, form, input, button, textarea, select, link, meta, base, style, svg, video, audio, source, maction, mglyph, annotation-xml";

function assertHarmless(root: Element): void {
  assert.equal(root.querySelector(FORBIDDEN), null, root.innerHTML);
  for (const element of root.querySelectorAll("*")) {
    for (const { name, value } of element.attributes) {
      assert.ok(!name.startsWith("on"), `${name} in ${element.outerHTML}`);
      assert.ok(!["href", "xlink:href", "action", "formaction", "srcset", "id", "name"].includes(name), name);
      if (name === "src") assert.ok(value.startsWith(BASE), value);
      if (name === "style") assert.doesNotMatch(value, /url|image|expression|\\|@/i);
      if (name === "data-external") assert.match(value, /^(https?|mailto):/i);
    }
  }
}

describe("escrever em Markdown", () => {
  it("Nota com fórmula: aparece formatada e o texto original é preservado", () => {
    const { show, view } = mount();
    const text = "A média $\\bar{x} = \\frac{1}{n}\\sum x_i$ e:\n\n$$\n\\int_0^1 x^2 dx\n$$\n";
    const preview = show(text);
    assert.equal(preview.querySelectorAll("math").length, 2);
    assert.ok(preview.querySelector("mfrac"));
    assert.equal(preview.querySelector("math[display=block]") !== null, true);
    assert.equal(view.state.doc.toString(), text);
    assertHarmless(preview);
  });

  it("títulos, listas, tabelas e código", () => {
    const { show } = mount();
    const preview = show("# T\n\n- a\n\n| x | y |\n|:-|-:|\n| 1 | 2 |\n\n```rust\nfn main() {}\n```\n");
    for (const selector of ["h1", "ul > li", "table th", "table td", "pre > code"]) {
      assert.ok(preview.querySelector(selector), selector);
    }
    assert.equal(preview.querySelectorAll("th")[1]?.getAttribute("style"), "text-align: right;");
  });

  it("cifrões que não são fórmula ficam como texto", () => {
    const { show } = mount();
    const preview = show("custa $5 e $10, R$5 e R$ 10, \\$x\\$ e `$y$`");
    assert.equal(preview.querySelector("math"), null);
    assert.match(preview.textContent, /custa \$5 e \$10, R\$5 e R\$ 10, \$x\$ e \$y\$/);
  });

  it("fórmula inválida mostra o texto original", () => {
    const { show } = mount();
    const preview = show("$\\frac{1}$");
    assert.equal(preview.querySelector(".sb-math-error")?.textContent, "$\\frac{1}$");
  });
});

describe("conteúdo não confiável", () => {
  const cases = [
    "<script>window.hacked = true</script>",
    '<img src="x" onerror="alert(1)">',
    '<iframe src="https://example.com"></iframe>',
    '<form action="https://example.com"><input name="password"></form>',
    '<a href="javascript:alert(1)">x</a>',
    "[x](javascript:alert(1))",
    "[x](JaVaScRiPt:alert(1))",
    "[x](&#106;avascript:alert(1))",
    "[x](vbscript:msgbox)",
    "[x](data:text/html,<script>alert(1)</script>)",
    "[x](file:///C:/Windows/win.ini)",
    "<javascript:alert(1)>",
    "![x](javascript:alert(1))",
    "![x](data:image/svg+xml;base64,PHN2Zz4=)",
    '[x](https://e.com/" onmouseover="alert(1))',
    `![" onerror="alert(1)](attachment:${SHA})`,
    '[[" onclick="alert(1)]]',
    "[[<img src=x onerror=alert(1)>]]",
    '```"><script>alert(1)</script>\nx\n```',
    "$\\href{javascript:alert(1)}{x}$",
    "$\\url{javascript:alert(1)}$",
    "$\\includegraphics{https://example.com/a.png}$",
    '$\\class{a" onclick="alert(1)}{x}$',
    "$\\id{document}{x}$",
    "$\\style{background:url(https://example.com/a)}{x}$",
    "$\\data{onclick=alert(1)}{x}$",
    "$\\color{red;background:url(https://example.com)}{x}$",
    "$\\colorbox{url(https://example.com)}{x}$",
    "$\\text{<script>alert(1)</script>}$",
    '$\\text{" style="background:url(https://example.com)}$',
    "$\\unknown<img src=x onerror=alert(1)>$",
    "$$\n</math><img src=x onerror=alert(1)>\n$$",
    "$\\def\\a{\\a\\a}\\a$",
  ];

  for (const text of cases) {
    it(`não executa nem carrega: ${JSON.stringify(text)}`, () => {
      const { show } = mount();
      assertHarmless(show(text));
    });
  }

  it("HTML bruto aparece como texto", () => {
    const { show } = mount();
    const preview = show("<b onclick=alert(1)>oi</b>");
    assert.equal(preview.querySelector("b"), null);
    assert.match(preview.textContent, /<b onclick=alert\(1\)>oi<\/b>/);
  });

  it("imagem remota não carrega: só o texto do link", () => {
    const { show } = mount();
    const preview = show("![gráfico](https://example.com/a.png)");
    assert.equal(preview.querySelector("img"), null);
    assert.equal(preview.querySelector("[data-external]")?.textContent, "gráfico");
  });

  it("título de ligação com dois-pontos é preservado", () => {
    const { show } = mount();
    const link = show("[[Python: dicas]]").querySelector("[data-wikilink]");
    assert.equal(link?.getAttribute("data-wikilink"), "Python: dicas");
  });
});
