import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { parseArgs } from "node:util";

const EXCEPTIONS = "scripts/scenario-exceptions.json";

const { values } = parseArgs({
  options: {
    root: { type: "string", default: join(import.meta.dirname, "..") },
    tudo: { type: "boolean", default: false },
  },
});
const root = resolve(values.root);

const slug = (text) =>
  text
    .normalize("NFD")
    .replace(/\p{M}/gu, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "_")
    .replace(/^_|_$/g, "");

const read = (path) => readFileSync(path, "utf8").replace(/^\uFEFF/, "");
const list = (dir) => (existsSync(dir) ? readdirSync(dir, { withFileTypes: true }) : []);
const directories = (dir) =>
  list(dir)
    .filter((entry) => entry.isDirectory())
    .map((entry) => entry.name)
    .sort();
const files = (dir, suffix) =>
  list(dir).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return files(path, suffix);
    return entry.name.endsWith(suffix) ? [path] : [];
  });
const shown = (path) => relative(root, path).replaceAll("\\", "/");

function parseSpec(path) {
  const sections = [];
  const renames = [];
  let operation = "";
  let requirement = null;
  let from = null;
  let fenced = false;
  read(path)
    .split(/\r?\n/)
    .forEach((line, index) => {
      if (/^\s*```/.test(line)) fenced = !fenced;
      if (fenced) return;
      let match;
      if ((match = line.match(/^## (.*)/))) {
        operation = match[1].trim().split(/\s+/)[0].toUpperCase();
        requirement = null;
      } else if (operation === "RENAMED" && (match = line.match(/(FROM|TO):\s*`?###\s*Requirement:\s*([^`]+)/))) {
        if (match[1] === "FROM") from = match[2].trim();
        else if (from) renames.push([from, match[2].trim()]);
      } else if ((match = line.match(/^### Requirement:\s*(.*)/))) {
        requirement = { operation, name: match[1].trim(), scenarios: [] };
        sections.push(requirement);
      } else if ((match = line.match(/^#### Scenario:\s*(.*?)\s*$/))) {
        if (!requirement) {
          requirement = { operation, name: "", scenarios: [] };
          sections.push(requirement);
        }
        requirement.scenarios.push({ name: match[1], file: shown(path), line: index + 1 });
      }
    });
  return { sections, renames };
}

function loadScenarios(changes) {
  const specs = new Map();
  const requirements = (spec) => {
    if (!specs.has(spec)) specs.set(spec, new Map());
    return specs.get(spec);
  };
  const apply = (base) => {
    for (const spec of directories(base)) {
      const path = join(base, spec, "spec.md");
      if (!existsSync(path)) continue;
      const { sections, renames } = parseSpec(path);
      const current = requirements(spec);
      for (const [from, to] of renames) {
        if (!current.has(from)) continue;
        current.set(to, current.get(from));
        current.delete(from);
      }
      for (const { operation, name, scenarios } of sections) {
        if (operation === "REMOVED") current.delete(name);
        else current.set(name, scenarios);
      }
    }
  };
  apply(join(root, "openspec/specs"));
  for (const change of changes) apply(join(root, "openspec/changes", change, "specs"));
  return [...specs].flatMap(([spec, current]) =>
    [...current.values()].flat().map((scenario) => ({ ...scenario, spec, slug: slug(scenario.name) })),
  );
}

function loadTasks(changes) {
  const tasks = [];
  for (const change of changes) {
    const path = join(root, "openspec/changes", change, "tasks.md");
    if (!existsSync(path)) continue;
    for (const match of read(path).matchAll(/^\s*- \[([ xX])\] (\d+(?:\.\d+)+)\b/gm)) {
      tasks.push({ change, id: match[2], done: match[1] !== " " });
    }
  }
  return tasks;
}

function stripRust(source) {
  const token = /\/\/[^\n]*|\/\*|\br(#*)"[\s\S]*?"\1|"(?:\\[\s\S]|[^"\\])*"|'(?:\\[^'\n]+|[^'\\\n])'/g;
  let out = "";
  let last = 0;
  let match;
  while ((match = token.exec(source))) {
    out += source.slice(last, match.index);
    if (match[0] === "/*") {
      const edge = /\/\*|\*\//g;
      edge.lastIndex = token.lastIndex;
      let depth = 1;
      let found;
      while (depth > 0 && (found = edge.exec(source))) depth += found[0] === "/*" ? 1 : -1;
      token.lastIndex = depth > 0 ? source.length : edge.lastIndex;
    } else if (!match[0].startsWith("//")) {
      out += '""';
    }
    last = token.lastIndex;
  }
  return out + source.slice(last);
}

function rustTests() {
  const item =
    /((?:#\[(?:[^[\]]|\[[^[\]]*\])*\]\s*)+)(?:pub(?:\s*\([^)]*\))?\s+)?(?:(?:const|async|unsafe)\s+)*fn\s+(\w+)/g;
  const found = new Map();
  for (const crate of directories(join(root, "crates"))) {
    for (const folder of ["src", "tests"]) {
      for (const path of files(join(root, "crates", crate, folder), ".rs")) {
        for (const [, attributes, name] of stripRust(read(path)).matchAll(item)) {
          if (!/#\[\s*(?:\w+\s*::\s*)*test\b/.test(attributes)) continue;
          if (/#\[\s*ignore\b|#\[\s*cfg_attr\b[^\]]*\bignore\b/.test(attributes)) continue;
          found.set(name, shown(path));
        }
      }
    }
  }
  return found;
}

function webTests() {
  const found = new Map();
  for (const path of files(join(root, "web/test"), ".ts")) {
    const source = read(path).replace(/^[ \t]*\/\*[\s\S]*?\*\//gm, "");
    if (/\bdescribe\.(skip|todo)\b|\bdescribe\([^\n]*\b(skip|todo)\s*:/.test(source)) continue;
    for (const match of source.matchAll(/^[ \t]*(?:it|test)\(\s*(["'`])((?:\\.|(?!\1)[^\\\n])*)\1([^\n]*)/gm)) {
      if (/\b(skip|todo)\s*:/.test(match[3])) continue;
      found.set(match[2], shown(path));
    }
  }
  return found;
}

function loadExceptions(failures) {
  const path = join(root, EXCEPTIONS);
  if (!existsSync(path)) return [];
  let data;
  try {
    data = JSON.parse(read(path));
  } catch (error) {
    failures.push(`${EXCEPTIONS}: JSON inválido: ${error.message}`);
    return [];
  }
  return Object.entries(data).flatMap(([task, entries]) => {
    if (!Array.isArray(entries)) {
      failures.push(`${EXCEPTIONS}: a tarefa "${task}" precisa ter uma lista`);
      return [];
    }
    return entries.flatMap((entry) => {
      const key = typeof entry === "string" ? entry : entry?.cenario;
      if (typeof key !== "string") {
        failures.push(`${EXCEPTIONS}: entrada sem "cenario" na tarefa "${task}"`);
        return [];
      }
      return [{ task, key, reason: entry.motivo }];
    });
  });
}

const failures = [];
const changes = directories(join(root, "openspec/changes")).filter((name) => name !== "archive");
const scenarios = loadScenarios(changes);
const tasks = loadTasks(changes);
const rust = rustTests();
const web = webTests();
const at = (scenario) => `${scenario.file}:${scenario.line}: ${scenario.spec}/${scenario.name}`;

if (scenarios.length === 0) failures.push("nenhum cenário encontrado em openspec/");

const byKey = new Map();
const bySlug = new Map();
for (const scenario of scenarios) {
  const key = `${scenario.spec}/${scenario.name}`;
  const same = bySlug.get(scenario.slug) ?? [];
  if (same.some((other) => other.spec === scenario.spec)) {
    failures.push(`nome de cenário repetido na mesma spec: ${at(scenario)}`);
  }
  bySlug.set(scenario.slug, [...same, scenario]);
  byKey.set(key, scenario);
}

for (const scenario of scenarios) {
  const unique = bySlug.get(scenario.slug).length === 1;
  const qualified = `${scenario.slug}_em_${slug(scenario.spec)}`;
  scenario.tests = [
    rust.get(qualified),
    web.get(`${scenario.name} (${scenario.spec})`),
    unique ? rust.get(scenario.slug) : undefined,
    unique ? web.get(scenario.name) : undefined,
  ].filter(Boolean);
}

for (const [name, same] of bySlug) {
  if (same.length === 1) continue;
  const path = rust.get(name) ?? web.get(same[0].name);
  if (!path) continue;
  const options = same.map((scenario) => `${name}_em_${slug(scenario.spec)}`).join(" ou ");
  failures.push(`${path}: teste "${name}" é ambíguo entre specs; use ${options}`);
}

const excused = new Map();
for (const { task, key, reason } of loadExceptions(failures)) {
  const where = `${EXCEPTIONS} (tarefa ${task}): ${key}`;
  const scenario = byKey.get(key);
  if (!scenario) failures.push(`${where}: cenário inexistente`);
  else if (excused.has(key)) failures.push(`${where}: exceção duplicada`);
  else {
    excused.set(key, { task, reason });
    if (scenario.tests.length > 0) failures.push(`${where}: cenário já coberto por ${scenario.tests[0]}`);
  }
}

for (const task of new Set([...excused.values()].map((exception) => exception.task))) {
  const [change, id] = task.includes("/") ? task.split("/") : [undefined, task];
  const found = tasks.filter((one) => one.id === id && (change === undefined || one.change === change));
  if (found.length === 0) failures.push(`${EXCEPTIONS}: a tarefa "${task}" não existe em tasks.md`);
  else if (found.length > 1) failures.push(`${EXCEPTIONS}: a tarefa "${task}" é ambígua; use "<change>/${task}"`);
  else if (found[0].done) {
    failures.push(`${EXCEPTIONS}: a tarefa "${task}" já está concluída; escreva os testes dos cenários dela`);
  }
}

for (const [key, scenario] of byKey) {
  if (scenario.tests.length === 0 && !excused.has(key)) failures.push(`sem teste e sem exceção: ${at(scenario)}`);
}

const count = (items) => {
  const covered = items.filter((one) => one.tests.length > 0).length;
  const waiting = items.filter((one) => one.tests.length === 0 && excused.has(`${one.spec}/${one.name}`)).length;
  const missing = items.length - covered - waiting;
  return `${items.length} cenários, ${covered} cobertos, ${waiting} em exceção, ${missing} sem teste`;
};

for (const spec of [...new Set(scenarios.map((one) => one.spec))].sort()) {
  console.log(`${spec}: ${count(scenarios.filter((one) => one.spec === spec))}`);
}
console.log(`total: ${count(scenarios)}`);

if (values.tudo) {
  console.log("\ncobertos:");
  for (const scenario of scenarios.filter((one) => one.tests.length > 0)) {
    console.log(`  ${at(scenario)} -> ${scenario.tests.join(", ")}`);
  }
  console.log("\nexceções por tarefa:");
  const ordered = [...excused].sort(([, a], [, b]) => a.task.localeCompare(b.task, "en", { numeric: true }));
  for (const [task, entries] of Map.groupBy(ordered, ([, exception]) => exception.task)) {
    console.log(`  ${task} (${entries.length}):`);
    for (const [key, { reason }] of entries) {
      console.log(`    ${at(byKey.get(key))}${reason ? ` [${reason}]` : ""}`);
    }
  }
}

if (failures.length > 0) {
  console.error(`\n${failures.length} problema(s):`);
  for (const failure of failures) console.error(`  ${failure}`);
  process.exitCode = 1;
}
