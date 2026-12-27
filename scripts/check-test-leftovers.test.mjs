import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, describe, it } from "node:test";

const SCRIPT = join(import.meta.dirname, "check-test-leftovers.mjs");

const base = mkdtempSync(join(tmpdir(), "sobras-"));
after(() => rmSync(base, { recursive: true, force: true }));

function run(code) {
  const env = { ...process.env, TEMP: base, TMP: base, TMPDIR: base };
  const command = [SCRIPT, process.execPath, "-e", code];
  const { status, stdout, stderr } = spawnSync(process.execPath, command, { encoding: "utf8", env });
  return { status, stdout, stderr, folder: /pasta temporária: (.+)/.exec(stdout)?.[1].trim() };
}

const make = (name) => `require("fs").mkdirSync(require("path").join(require("os").tmpdir(), "${name}"))`;

describe("check-test-leftovers", () => {
  it("passa e apaga a pasta própria quando nada sobra", () => {
    const result = run("process.exit(0)");
    assert.equal(result.status, 0, result.stderr);
    assert.equal(existsSync(result.folder), false);
  });

  it("falha e lista o que sobrou, sem apagar", () => {
    const result = run(make(".tmpAbc123"));
    assert.equal(result.status, 1);
    assert.match(result.stderr, /\.tmpAbc123/);
    assert.equal(existsSync(join(result.folder, ".tmpAbc123")), true);
  });

  it("ignora o que não é pasta temporária dos testes", () => {
    const result = run(make("outra-coisa"));
    assert.equal(result.status, 0, result.stderr);
  });

  it("devolve o código de saída do comando que falhou", () => {
    assert.equal(run("process.exit(101)").status, 101);
  });

  it("deixa a trava das janelas na pasta temporária original", () => {
    const code = "console.log('trava=' + process.env.BRAIN_TEST_LOCK_FOLDER)";
    assert.match(run(code).stdout, new RegExp(`trava=${base.replaceAll("\\", "\\\\")}`));
  });
});
