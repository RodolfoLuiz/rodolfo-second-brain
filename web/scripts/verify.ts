import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { bundle, root } from "./bundle.ts";

const committed = join(root, "dist");
const fresh = mkdtempSync(join(tmpdir(), "brain-web-"));
try {
  await bundle(fresh);
  const names = (directory: string) => (existsSync(directory) ? readdirSync(directory) : []);
  const different = [...new Set([...names(fresh), ...names(committed)])].sort().filter((name) => {
    const paths = [join(fresh, name), join(committed, name)] as const;
    return !paths.every((path) => existsSync(path)) || !readFileSync(paths[0]).equals(readFileSync(paths[1]));
  });
  if (different.length > 0) {
    process.stderr.write(`web/dist is out of date (run "npm run build"): ${different.join(", ")}\n`);
    process.exitCode = 1;
  }
} finally {
  rmSync(fresh, { recursive: true, force: true });
}
