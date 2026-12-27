import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { build, type Plugin } from "esbuild";

export const root = fileURLToPath(new URL("..", import.meta.url));

const ALLOWED_LICENSES = ["MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Python-2.0"];
const PACKAGE_PATH = /^(?:.*node_modules\/)(@[^/]+\/[^/]+|[^/]+)\//;

const withoutBundledFont: Plugin = {
  name: "without-bundled-font",
  setup(builder) {
    builder.onLoad({ filter: /Temml-Local\.css$/ }, ({ path }) => ({
      contents: readFileSync(path, "utf8").replace(/@font-face\s*\{[^}]*\}/g, ""),
      loader: "css",
    }));
  },
};

const FOLIATE = join(root, "vendor", "foliate-js");
const UPSTREAM_SANDBOX = "setAttribute('sandbox', 'allow-same-origin allow-scripts')";
const SECTION_SANDBOX = "setAttribute('sandbox', 'allow-same-origin')";
const UNUSED = /^\.\/(comic-book|fb2|mobi|pdf|tts|vendor\/fflate)\.js$/;

const foliate: Plugin = {
  name: "foliate",
  setup(builder) {
    builder.onResolve({ filter: /^foliate\// }, ({ path }) => ({ path: join(FOLIATE, path.slice("foliate/".length)) }));
    builder.onResolve({ filter: UNUSED }, ({ path }) => ({ path, namespace: "unused" }));
    builder.onLoad({ filter: /.*/, namespace: "unused" }, () => ({ contents: "export {};", loader: "js" }));
    builder.onResolve({ filter: /^\.\/vendor\/zip\.js$/ }, () =>
      builder.resolve("@zip.js/zip.js/lib/zip-core.js", { resolveDir: root, kind: "import-statement" }),
    );
    builder.onLoad({ filter: /(paginator|fixed-layout)\.js$/ }, ({ path }) => {
      const source = readFileSync(path, "utf8");
      if (source.split(UPSTREAM_SANDBOX).length !== 2) throw new Error(`sandbox not found once in ${path}`);
      return { contents: source.replace(UPSTREAM_SANDBOX, SECTION_SANDBOX), loader: "js" };
    });
  },
};

function lf(text: string): string {
  return text.replace(/\r\n?/g, "\n").trimEnd();
}

function chooseLicense(name: string, expression: string): string {
  const options = expression.replace(/[()]/g, "").split(" OR ");
  const chosen = ALLOWED_LICENSES.find((license) => options.includes(license));
  if (!chosen) throw new Error(`license not allowed in the bundle: ${name} (${expression})`);
  return chosen;
}

function licenseNotices(inputs: string[]): string {
  const directories = new Map<string, string>();
  for (const input of inputs) {
    const match = PACKAGE_PATH.exec(input);
    if (match?.[1]) directories.set(match[0], match[1]);
  }
  const notices = [...directories].map(([directory, name]) => {
    const path = join(root, directory);
    const manifest = JSON.parse(readFileSync(join(path, "package.json"), "utf8"));
    const files = readdirSync(path)
      .filter((file) => /^(licen[cs]e|copying|notice)/i.test(file))
      .sort();
    if (files.length === 0) throw new Error(`no license file: ${name}`);
    const texts = files.map((file) => lf(readFileSync(join(path, file), "utf8")));
    const license = chooseLicense(name, manifest.license);
    return `${name} ${manifest.version}\nLicense: ${license}\n\n${texts.join("\n\n")}\n`;
  });
  if (inputs.some((input) => input.startsWith("vendor/foliate-js/"))) {
    const text = lf(readFileSync(join(FOLIATE, "LICENSE"), "utf8"));
    notices.push(`foliate-js 78914aef4466eb960965702401634c2cb348e9b1\nLicense: MIT\n\n${text}\n`);
  }
  return [...new Set(notices)].sort().join(`\n${"-".repeat(80)}\n\n`);
}

export async function bundle(outdir: string): Promise<void> {
  const shared = {
    absWorkingDir: root,
    outdir,
    bundle: true,
    minify: true,
    format: "iife",
    target: "chrome120",
    charset: "utf8",
    legalComments: "none",
    metafile: true,
    logLevel: "warning",
  } as const;
  const results = [
    await build({
      ...shared,
      entryPoints: { editor: "src/main.ts" },
      globalName: "BrainEditor",
      plugins: [withoutBundledFont],
    }),
    await build({ ...shared, entryPoints: { reader: "src/reader/main.ts" }, plugins: [foliate] }),
  ];
  const inputs = results.flatMap((result) =>
    Object.values(result.metafile.outputs).flatMap((output) =>
      Object.entries(output.inputs)
        .filter(([, input]) => input.bytesInOutput > 0)
        .map(([path]) => path),
    ),
  );
  writeFileSync(join(outdir, "THIRD_PARTY_LICENSES.txt"), licenseNotices(inputs));
}
