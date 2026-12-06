#!/usr/bin/env node
// A deterministic subprocess for the Rust scheduler tests. A marker in the
// destination lets the test release each video independently.
import { access, writeFile } from "node:fs/promises";
import { join, dirname } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
const [, , , command, id, , directory] = process.argv;
if (command !== "download") process.exit(2);
console.log(
  JSON.stringify({
    kind: "metadata",
    title: id,
    author: "Fixture",
    resolution: 1080,
    extension: "mp4",
    total: 16,
  }),
);
const marker = join(dirname(directory), id + ".release");
while (
  !(await access(marker).then(
    () => true,
    () => false,
  ))
)
  await delay(20);
await writeFile(join(directory, "result.mp4"), "fixture transfer");
console.log(JSON.stringify({ kind: "ready", extension: "mp4" }));
