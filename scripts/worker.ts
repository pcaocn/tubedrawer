import { copyFileSync, mkdirSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { resolve } from "node:path";

const target = "aarch64-apple-darwin";
const dir = resolve("src-tauri/binaries");
mkdirSync(dir, { recursive: true });

function build(command: string, args: string[]) {
  const result = spawnSync(command, args, { stdio: "inherit" });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
}

build("cargo", ["build", "--release", "--locked", "--manifest-path", "native/Cargo.toml", "--target", target]);
copyFileSync(resolve("native/target", target, "release/tubedrawer-native"), resolve(dir, "tubedrawer-worker-" + target));
build("bun", ["build", "--compile", "--target=bun-darwin-arm64", "engine/src/helper.ts", "--outfile", resolve(dir, "tubedrawer-helper-" + target)]);
