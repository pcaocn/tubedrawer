import { open, rename, mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { VerificationRejected } from "./sabr.ts";
import { inspect, playlist } from "./youtube.ts";
import { mergeTracks, validateMedia } from "./media.ts";

const emit = (value: object) =>
  process.stdout.write(JSON.stringify(value) + "\n");
async function save(
  stream: ReadableStream<ArrayBufferView>,
  path: string,
  progress: (n: number) => void,
) {
  const file = await open(path, "wx");
  const reader = stream.getReader();
  try {
    for (;;) {
      const { value, done } = await reader.read();
      if (done) break;
      const data = new Uint8Array(
        value.buffer,
        value.byteOffset,
        value.byteLength,
      );
      await file.writeFile(data);
      progress(data.length);
    }
  } finally {
    reader.releaseLock();
    await file.close();
  }
}

async function main() {
  const [command, id, quality = "best", dir] = process.argv.slice(2);
  if (command === "--self-test" && id) {
    const temp = await mkdtemp(join(tmpdir(), "tubedrawer-check-"));
    try {
      const path = join(temp, "result.mp4");
      await mergeTracks(join(id, "video.mp4"), join(id, "audio.m4a"), path);
      await validateMedia(path, 3);
      emit({ kind: "verified", tracks: ["video", "audio"], duration: 3 });
    } finally {
      await rm(temp, { recursive: true, force: true });
    }
    return;
  }
  if (command === "playlist" && /^[\w-]{2,128}$/.test(id)) {
    emit({ kind: "playlist", ...(await playlist(id)) });
    return;
  }
  if (
    command !== "download" ||
    !/^[\w-]{11}$/.test(id) ||
    !dir ||
    (quality !== "best" && quality !== "1080" && quality !== "720")
  )
    throw new Error("Invalid download request.");
  const media = await inspect(id, quality);
  const { resolution, extension, total } = media;
  emit({
    kind: "metadata",
    title: media.title,
    author: media.author,
    resolution,
    extension,
    total,
  });
  let bytes = 0,
    last = 0;
  const progress = (n: number) => {
    bytes += n;
    if (Date.now() - last >= 250) {
      emit({ kind: "progress", bytes, total });
      last = Date.now();
    }
  };
  const target = join(dir, "result." + extension);
  if ("hls" in media) {
    try {
      await media.hls.write(target, progress);
    } finally {
      media.hls.dispose();
    }
    emit({ kind: "progress", bytes, total });
  } else {
    const streams = await media.open();
    const video = join(dir, "video.part"),
      audio = join(dir, "audio.part");
    try {
      const writes = [save(streams.video, video, progress)];
      if (streams.audio) writes.push(save(streams.audio, audio, progress));
      await Promise.all(writes);
    } finally {
      await streams.stop();
    }
    emit({ kind: "progress", bytes, total });
    if (media.plan.audio) {
      emit({ kind: "stage", stage: "Merging" });
      await mergeTracks(video, audio, target);
    } else await rename(video, target);
  }
  emit({ kind: "stage", stage: "Validating" });
  await validateMedia(target, media.duration);
  emit({ kind: "ready", extension });
}
main().catch((err) => {
  const message = String(err?.message ?? err)
    .replace(/https?:\/\/[^\s]+/g, "[media URL]")
    .slice(0, 350);
  emit({
    kind: "error",
    code:
      err instanceof VerificationRejected ? "verification_rejected" : undefined,
    message,
  });
  process.exitCode = 1;
});
