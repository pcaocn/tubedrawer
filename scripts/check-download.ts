import { execFile } from "node:child_process";
import { mkdtemp, rm, stat } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import { validateMedia } from "../engine/src/media.ts";
import { parseLink } from "../src/links.ts";

const exec = promisify(execFile);
const options = { timeout: 30 * 60_000, maxBuffer: 8 * 1024 * 1024 };
const args = process.argv.slice(2);
const compare = args.includes("--compare");
const links = args.filter((arg) => arg !== "--compare");
if (links.length !== 1)
  throw new Error("Pass one YouTube video URL and optionally --compare.");
const item = parseLink(links[0]);
if (item.kind !== "video")
  throw new Error("The comparison takes a single video URL.");
const url = "https://www.youtube.com/watch?v=" + item.id;
const dir = await mkdtemp(join(tmpdir(), "tubedrawer-live-"));

async function verify(
  name: string,
  run: () => Promise<{ path: string; duration?: number }>,
) {
  console.log(`${name} started`);
  try {
    const { path, duration } = await run();
    await validateMedia(path, duration);
    console.log(
      `${name} passed (${(await stat(path)).size} bytes, verified audio and video).`,
    );
  } catch (error) {
    // Worker/CLI logs can contain expiring media URLs. Print only the reason.
    const e = error as Error & {
      stdout?: string;
      stderr?: string;
      code?: string;
    };
    const report = e.stdout
      ?.split("\n")
      .find((line) => /^selection [\w.+-]+ [\w.+-]+$/.test(line));
    if (report) console.log(name + " " + report);
    let workerError: string | undefined;
    for (const line of (e.stdout ?? "").split("\n")) {
      if (!line.startsWith("{")) continue;
      try {
        const event = JSON.parse(line);
        if (event?.kind === "error" && typeof event.message === "string")
          workerError = event.message;
      } catch {
        // Other subprocess output can include unstructured diagnostics.
      }
    }
    const cliError = e.stderr
      ?.split("\n")
      .findLast((line) => line.startsWith("ERROR:"));
    const message = workerError ?? cliError ??
        (e.code === "ENOENT"
          ? "Executable missing"
          : e.message.split("\n")[0]);
    console.error(
      `${name} failed: ${String(message).replace(/https?:\/\/\S+/g, "[URL]")}`,
    );
    process.exitCode = 1;
  }
}

try {
  await verify("TubeDrawer", async () => {
    const { stdout } = await exec(
      "src-tauri/binaries/tubedrawer-worker-aarch64-apple-darwin",
      ["download", item.id, "best", dir],
      options,
    );
    const last = JSON.parse(stdout.trim().split("\n").at(-1)!);
    if (last.kind !== "ready" || !["mp4", "webm"].includes(last.extension))
      throw new Error("Worker exited without a verified output.");
    return { path: join(dir, "result." + last.extension) };
  });
  if (compare) {
    await verify("yt-dlp", async () => {
      const { stdout } = await exec(
        "yt-dlp",
        [
          "--ignore-config",
          "--no-playlist",
          "--no-progress",
          "--no-simulate",
          "--print",
          "before_dl:selection %(format_id)s %(protocol)s",
          "--print",
          "after_move:saved %(ext)s %(duration)s",
          ...(process.env.SSL_CERT_FILE
            ? ["--compat-options", "no-certifi"]
            : []),
          "-o",
          join(dir, "reference.%(ext)s"),
          "--",
          url,
        ],
        options,
      );
      const saved = /^saved (\w+) ([\d.]+)$/m.exec(stdout);
      if (!saved || !(Number(saved[2]) > 0))
        throw new Error(
          "yt-dlp did not report a complete output and source duration.",
        );
      const selection = /^selection [\w.+-]+ [\w.+-]+$/m.exec(stdout);
      if (selection) console.log("yt-dlp " + selection[0]);
      return {
        path: join(dir, "reference." + saved[1]),
        duration: Number(saved[2]),
      };
    });
  }
} finally {
  await rm(dir, { recursive: true, force: true });
}
