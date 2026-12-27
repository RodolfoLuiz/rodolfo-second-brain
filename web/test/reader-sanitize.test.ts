import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { sanitizeCss, sanitizeMarkup } from "../src/reader/sanitize.ts";
import { dom } from "./dom.ts";

const parser = dom.window.DOMParser as unknown as typeof DOMParser;
Object.assign(globalThis, { DOMParser: parser, XMLSerializer: dom.window.XMLSerializer });

const HOST = "http://127.0.0.2:4999";

const page = (body: string, head = "") =>
  `<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml" ` +
  `xmlns:xlink="http://www.w3.org/1999/xlink"><head><title>t</title>${head}</head><body>${body}</body></html>`;

const clean = (body: string, head = "") => sanitizeMarkup(page(body, head), "application/xhtml+xml");
const parsed = (text: string) => new parser().parseFromString(text, "application/xhtml+xml");

describe("saneamento do livro", () => {
  it("não deixa endereço de rede em nenhum atributo que carrega recurso", () => {
    const hostile = clean(
      `<img src="${HOST}/a" srcset="${HOST}/b 1x, ok.png 2x"/><video poster="${HOST}/c" src="//127.0.0.2/d"/>` +
        `<object data="${HOST}/e"/><embed src="${HOST}/f"/><iframe src="${HOST}/g" srcdoc="&lt;img&gt;"/>` +
        `<form action="${HOST}/h"><input type="image" src="${HOST}/i" formaction="${HOST}/j"/></form>` +
        `<svg xmlns="http://www.w3.org/2000/svg"><image href="${HOST}/k"/><image xlink:href="${HOST}/l"/>` +
        `<use xlink:href="${HOST}/m#x"/><rect fill="url(${HOST}/n)"/><set attributeName="href" to="${HOST}/o"/></svg>` +
        `<table background="${HOST}/p"/><a href="#x" ping="${HOST}/q">q</a><img src="HtTp:\\\\127.0.0.2\\r"/>`,
      `<base href="${HOST}/base/"/><link rel="preconnect" href="${HOST}"/><link rel="dns-prefetch" href="${HOST}"/>` +
        `<link rel="preload" as="image" href="${HOST}/s" imagesrcset="${HOST}/t 1x"/>` +
        `<link rel="stylesheet" href="${HOST}/u"/><meta http-equiv="refresh" content="0;url=${HOST}/v"/>`,
    );
    const document = parsed(hostile);
    const carrying = [...document.querySelectorAll("*")].flatMap((element) =>
      [...element.attributes]
        .filter(({ name, value }) => !name.startsWith("xmlns") && name !== "content" && /127\.0\.0\.2/.test(value))
        .map(({ name }) => `${element.localName} ${name}`),
    );
    assert.deepEqual(carrying, []);
    assert.equal(document.querySelector("meta")?.hasAttribute("http-equiv"), false);
    assert.equal(document.querySelector("iframe")?.hasAttribute("srcdoc"), false);
    assert.equal(document.querySelector("link[rel~=preconnect], link[rel~=preload], link[rel~=dns-prefetch]"), null);
  });

  it("neutraliza scripts, manipuladores de evento e endereços executáveis sem criar nem remover nós", () => {
    const source = page(
      `<p onclick="x()" ONLOAD="y()">texto</p><a href="javascript:alert(1)">j</a><a href="vbscript:x">v</a>` +
        `<a href="file:///c:/x">f</a><script src="local.js"/><script>boom()</script>` +
        `<svg xmlns="http://www.w3.org/2000/svg" onload="z()"><script>s()</script></svg>` +
        `<iframe src="data:text/html,x"/><object data="data:text/html,x"/>`,
    );
    const before = parsed(source).querySelectorAll("*").length;
    const document = parsed(sanitizeMarkup(source, "application/xhtml+xml"));
    assert.equal(document.querySelectorAll("*").length, before);
    assert.equal(document.body.textContent, parsed(source).body.textContent);
    for (const script of document.querySelectorAll("script")) {
      assert.equal(script.getAttribute("type"), "text/plain");
      assert.equal(script.hasAttribute("src"), false);
    }
    assert.equal(
      [...document.querySelectorAll("*")].some((e) => [...e.attributes].some((a) => /^on/i.test(a.localName))),
      false,
    );
    for (const element of document.querySelectorAll("a, iframe, object")) {
      assert.equal(element.hasAttribute("href") || element.hasAttribute("src") || element.hasAttribute("data"), false);
    }
  });

  it("guarda o endereço externo dos links para o app mostrar e preserva o que é interno", () => {
    const document = parsed(
      clean(
        `<a href="${HOST}/x?y=1">e</a><a href="mailto:a@b.co">m</a><a href="cap2.xhtml#p">i</a>` +
          `<a href="#nota">n</a><img src="blob:http://livro.localhost/1"/><img src="data:image/png;base64,AA=="/>`,
      ),
    );
    assert.deepEqual(
      [...document.querySelectorAll("a, img")].map((e) => e.getAttribute("href") ?? e.getAttribute("src")),
      [
        `externo:${HOST}/x?y=1`,
        "externo:mailto:a@b.co",
        "cap2.xhtml#p",
        "#nota",
        "blob:http://livro.localhost/1",
        "data:image/png;base64,AA==",
      ],
    );
  });

  it("saneia também o documento HTML e o SVG solto", () => {
    const html = sanitizeMarkup(`<p onclick=x()>oi<img src="${HOST}/a"></p>`, "text/html");
    assert.ok(!html.includes("127.0.0.2") && !html.includes("onclick") && html.includes("oi"));
    const svg = sanitizeMarkup(
      `<?xml version="1.0"?><?xml-stylesheet href="${HOST}/s.css"?><svg xmlns="http://www.w3.org/2000/svg" ` +
        `onload="x()"><image href="${HOST}/a"/></svg>`,
      "image/svg+xml",
    );
    assert.ok(!svg.includes("127.0.0.2") && !svg.includes("onload"));
  });

  it("troca os endereços de rede do CSS, inclusive escapados, e mantém o resto", () => {
    const hostile = [
      `@import url(${HOST}/1);`,
      `@import "${HOST}/2";`,
      `@import url("data:text/css,@import url(${HOST}/3)");`,
      `a{background:url( '${HOST}/4' )}`,
      `b{background:u\\72l(${HOST}/5)}`,
      `c{background:url(\\68ttp://127.0.0.2/6)}`,
      `d{background:image-set("${HOST}/7" 1x)}`,
      `@font-face{font-family:x;src:url(//127.0.0.2/8)}`,
    ].join("\n");
    assert.ok(!sanitizeCss(hostile).includes("127.0.0.2"), sanitizeCss(hostile));
    const kept = `p::before{content:"Obs.: // nota"} a{background:url("blob:http://livro.localhost/1")} /* ${HOST} */ q{src:url(data:font/woff2;base64,AA==)}`;
    assert.equal(sanitizeCss(kept), kept);
  });
});
