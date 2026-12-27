import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readdirSync, readFileSync } from "node:fs";
import { describe, it } from "node:test";

const folder = new URL("../vendor/foliate-js/", import.meta.url);
const read = (name: string) => readFileSync(new URL(name, folder));

describe("foliate-js embutido", () => {
  it("os arquivos são os do commit registrado", () => {
    const listed = read("SHA256SUMS")
      .toString()
      .trim()
      .split("\n")
      .map((line) => line.split(/\s+\*?/) as [string, string]);
    const present = readdirSync(folder).filter((name) => name.endsWith(".js") || name === "LICENSE");
    assert.deepEqual(listed.map(([, name]) => name).sort(), present.sort());
    for (const [sum, name] of listed) assert.equal(createHash("sha256").update(read(name)).digest("hex"), sum, name);
    assert.match(read("ORIGEM.md").toString(), /78914aef4466eb960965702401634c2cb348e9b1/);
  });

  it("o pacote versionado abre as seções do livro sem allow-scripts", () => {
    const bundled = readFileSync(new URL("../dist/reader.js", import.meta.url), "utf8");
    assert.ok(!/setAttribute\(\s*.sandbox.\s*,\s*.allow-same-origin allow-scripts/.test(bundled));
    assert.match(bundled, /setAttribute\(\s*.sandbox.\s*,\s*.allow-same-origin.\s*\)/);
    assert.match(readFileSync(new URL("../dist/THIRD_PARTY_LICENSES.txt", import.meta.url), "utf8"), /foliate-js/);
  });
});
