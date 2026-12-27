import { spawnSync } from "node:child_process";
import { mkdtempSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const given = process.argv.slice(2);
const [program, ...args] = given.length > 0 ? given : ["cargo", "test", "--locked"];

const folder = mkdtempSync(join(tmpdir(), "rsb-testes-"));
console.log(`pasta temporária: ${folder}`);

const { status, error } = spawnSync(program, args, {
  stdio: "inherit",
  env: { ...process.env, TEMP: folder, TMP: folder, TMPDIR: folder, BRAIN_TEST_LOCK_FOLDER: tmpdir() },
});
if (error) console.error(error.message);

const left = readdirSync(folder).filter((name) => name.startsWith(".tmp"));
if (left.length > 0) {
  console.error(`os testes deixaram ${left.length} pasta(s) em ${folder}:`);
  for (const name of left.slice(0, 20)) {
    console.error(`  ${name}: ${readdirSync(join(folder, name)).join(", ")}`);
  }
} else {
  try {
    rmSync(folder, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
  } catch (failure) {
    console.error(`não consegui apagar ${folder}: ${failure.code}`);
  }
}

process.exit(status !== 0 ? (status ?? 1) : left.length > 0 ? 1 : 0);
