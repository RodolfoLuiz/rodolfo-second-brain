import { rmSync } from "node:fs";
import { join } from "node:path";
import { bundle, root } from "./bundle.ts";

const dist = join(root, "dist");
rmSync(dist, { recursive: true, force: true });
await bundle(dist);
