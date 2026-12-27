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
  return [...new Set(notices)].sort().join(`\n${"-".repeat(80)}\n\n`);
}

export async function bundle(outdir: string): Promise<void> {
  const result = await build({
    absWorkingDir: root,
    entryPoints: { editor: "src/main.ts" },
    outdir,
    bundle: true,
    minify: true,
    format: "iife",
    globalName: "BrainEditor",
    target: "chrome120",
    charset: "utf8",
    legalComments: "none",
    metafile: true,
    logLevel: "warning",
    plugins: [withoutBundledFont],
  });
  const inputs = Object.values(result.metafile.outputs).flatMap((output) =>
    Object.entries(output.inputs)
      .filter(([, input]) => input.bytesInOutput > 0)
      .map(([path]) => path),
  );
  writeFileSync(join(outdir, "THIRD_PARTY_LICENSES.txt"), licenseNotices(inputs));
}
