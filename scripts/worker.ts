import { mkdirSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { resolve } from "node:path";
const dir = "src-tauri/binaries";
mkdirSync(dir, { recursive: true });
const file = resolve(dir, "tubedrawer-worker-aarch64-apple-darwin");
const result = spawnSync(
  "bun",
  [
    "build",
    "--compile",
    "--target=bun-darwin-arm64",
    "engine/src/worker.ts",
    "--outfile",
    file,
  ],
  { stdio: "inherit" },
);
if (result.error) throw result.error;
process.exitCode = result.status ?? 1;
