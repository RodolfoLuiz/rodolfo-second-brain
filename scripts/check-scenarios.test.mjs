import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { after, describe, it } from "node:test";

const SCRIPT = join(import.meta.dirname, "check-scenarios.mjs");
const CHANGE = "openspec/changes/app";
const EXCEPTIONS = "scripts/scenario-exceptions.json";
const TASKS = "- [x] 1.1 feito\n- [ ] 2.1 depois\n";

const roots = [];
after(() => {
  for (const root of roots) rmSync(root, { recursive: true, force: true });
});

const spec = (...names) =>
  `## ADDED Requirements\n\n### Requirement: R\n\n${names.map((name) => `#### Scenario: ${name}\n- **WHEN** a\n`).join("\n")}`;
const rust = (...names) => names.map((name) => `#[test]\nfn ${name}() {}\n`).join("\n");

function run(files, ...args) {
  const root = mkdtempSync(join(tmpdir(), "cenarios-"));
  roots.push(root);
  for (const [path, content] of Object.entries({ [`${CHANGE}/tasks.md`]: TASKS, ...files })) {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), typeof content === "string" ? content : JSON.stringify(content));
  }
  const { status, stdout, stderr } = spawnSync(process.execPath, [SCRIPT, "--root", root, ...args], {
    encoding: "utf8",
  });
  return { status, stdout, stderr };
}

const notes = `${CHANGE}/specs/notes/spec.md`;
const mcp = `${CHANGE}/specs/mcp-access/spec.md`;
const tests = "crates/x/tests/scenarios.rs";

function passes(result) {
  assert.equal(result.status, 0, result.stderr);
}

function fails(result, message) {
  assert.equal(result.status, 1, result.stdout);
  assert.match(result.stderr, message);
}

describe("correspondência", () => {
  it("nome sem acentos em snake_case casa com o teste, inclusive dentro de proptest e async", () => {
    passes(
      run({
        [notes]: spec("Cadeia de ligações", "Ação à vista", "Décimo 4,5"),
        [tests]: `proptest! {\n  #[test]\n  fn cadeia_de_ligacoes(a in 0..1) {}\n}\n#[tokio::test]\nasync fn acao_a_vista() {}`,
        "crates/x/src/lib.rs": "mod tests {\n    #[test]\n    #[should_panic]\n    pub(crate) fn decimo_4_5() {}\n}",
      }),
    );
  });

  for (const [case_, source] of [
    ["sem atributo de teste", "fn uma_nota() {}"],
    ["ignorado", "#[test]\n#[ignore]\nfn uma_nota() {}"],
    ["ignorado com motivo", '#[ignore = "lento"]\n#[test]\nfn uma_nota() {}'],
    ["em comentário de linha", "// #[test]\n// fn uma_nota() {}"],
    ["em comentário de bloco aninhado", "/* /* */\n#[test]\nfn uma_nota() {}\n*/"],
    ["dentro de texto", 'const A: &str = r#"\n#[test]\nfn uma_nota() {}\n"#;'],
  ]) {
    it(`não conta função ${case_}`, () => {
      fails(run({ [notes]: spec("Uma nota"), [tests]: source }), /sem teste e sem exceção: .*spec\.md:5: notes\/Uma nota/);
    });
  }

  it("teste web conta só com o título igual ao cenário", () => {
    const web = (body) => run({ [notes]: spec("Uma nota"), "web/test/a.test.ts": body });
    passes(web('describe("x", () => {\n  it("Uma nota", () => {});\n});'));
    for (const body of [
      'it("Uma nota: em parte", () => {});',
      'it.skip("Uma nota", () => {});',
      'it("Uma nota", { skip: true }, () => {});',
      'describe.skip("x", () => {\n  it("Uma nota", () => {});\n});',
      '// it("Uma nota", () => {});',
    ]) {
      fails(web(body), /sem teste e sem exceção/);
    }
  });
});

describe("nomes repetidos entre specs", () => {
  const specs = { [notes]: spec("Por ferramenta"), [mcp]: spec("Por ferramenta") };

  it("o nome sem sufixo é recusado", () => {
    fails(run({ ...specs, [tests]: rust("por_ferramenta") }), /"por_ferramenta" é ambíguo/);
  });

  it("o sufixo com a spec conta só para ela", () => {
    fails(run({ ...specs, [tests]: rust("por_ferramenta_em_notes") }), /sem teste e sem exceção: .*mcp-access\/Por/);
    passes(run({ ...specs, [tests]: rust("por_ferramenta_em_notes", "por_ferramenta_em_mcp_access") }));
  });

  it("no web o sufixo é a spec entre parênteses", () => {
    const web = 'it("Por ferramenta (notes)", () => {});\nit("Por ferramenta (mcp-access)", () => {});';
    passes(run({ ...specs, "web/test/a.test.ts": web }));
  });

  it("repetido na mesma spec falha", () => {
    fails(run({ [notes]: spec("A", "A"), [tests]: rust("a") }), /repetido na mesma spec/);
  });
});

describe("exceções", () => {
  const files = (exceptions, source = "") => ({ [notes]: spec("A"), [tests]: source, [EXCEPTIONS]: exceptions });

  it("cenário sem teste em exceção de tarefa aberta passa", () => {
    passes(run(files({ "2.1": [{ cenario: "notes/A", motivo: "parcial" }] })));
  });

  for (const [rule, exceptions, message, source] of [
    ["cenário inexistente", { "2.1": ["notes/A", "notes/B"] }, /notes\/B: cenário inexistente/],
    ["cenário já coberto", { "2.1": ["notes/A"] }, /já coberto por crates\/x/, rust("a")],
    ["exceção duplicada", { "2.1": ["notes/A", "notes/A"] }, /exceção duplicada/],
    ["tarefa inexistente", { "9.9": ["notes/A"] }, /"9\.9" não existe/],
    ["tarefa concluída", { "1.1": ["notes/A"] }, /"1\.1" já está concluída/],
    ["JSON inválido", "{", /JSON inválido/],
    ["grupo que não é lista", { "2.1": "notes/A" }, /precisa ter uma lista/],
    ["entrada sem cenário", { "2.1": [{ motivo: "x" }] }, /sem "cenario"/],
  ]) {
    it(`falha: ${rule}`, () => {
      fails(run(files(exceptions, source)), message);
    });
  }

  it("tarefa presente em duas changes exige o nome da change", () => {
    const other = { "openspec/changes/outra/tasks.md": "- [ ] 2.1 outra\n" };
    fails(run({ ...files({ "2.1": ["notes/A"] }), ...other }), /"2\.1" é ambígua/);
    passes(run({ ...files({ "app/2.1": ["notes/A"] }), ...other }));
  });

  it("--tudo lista as exceções por tarefa com arquivo e linha", () => {
    const result = run(files({ "2.1": [{ cenario: "notes/A", motivo: "parcial" }] }), "--tudo");
    assert.match(result.stdout, /2\.1 \(1\):\n\s+openspec\/changes\/app\/specs\/notes\/spec\.md:5: notes\/A \[parcial\]/);
  });
});

describe("specs principais e deltas", () => {
  const main = "openspec/specs/notes/spec.md";
  const base = "## Requirements\n\n### Requirement: R\n\n#### Scenario: A\n\n### Requirement: S\n\n#### Scenario: B\n";

  it("depois do arquivamento lê openspec/specs e ignora archive", () => {
    const archived = { "openspec/changes/archive/velha/specs/notes/spec.md": spec("Z") };
    passes(run({ [main]: base, [tests]: rust("a", "b"), ...archived }));
    fails(run({ [main]: base, [tests]: rust("a") }), /openspec\/specs\/notes\/spec\.md:9: notes\/B/);
  });

  it("REMOVED e MODIFIED substituem os cenários do requisito", () => {
    const delta =
      "## MODIFIED Requirements\n\n### Requirement: R\n\n#### Scenario: C\n\n## REMOVED Requirements\n\n### Requirement: S\n";
    passes(run({ [main]: base, [notes]: delta, [tests]: rust("c") }));
  });

  it("RENAMED seguido de MODIFIED não deixa o cenário antigo", () => {
    const delta =
      "## RENAMED Requirements\n- FROM: `### Requirement: R`\n- TO: `### Requirement: T`\n\n" +
      "## MODIFIED Requirements\n\n### Requirement: T\n\n#### Scenario: C\n";
    passes(run({ [main]: base, [notes]: delta, [tests]: rust("b", "c") }));
  });

  it("sem nenhum cenário falha", () => {
    fails(run({}), /nenhum cenário encontrado/);
  });
});
