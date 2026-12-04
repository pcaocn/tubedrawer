import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { chooseTracks, type Track } from "../engine/src/formats.ts";
import { mergeTracks, validateMedia } from "../engine/src/media.ts";
import { parseLink } from "../src/links.ts";

const video: Track = {
  itag: 18,
  mime_type: "video/mp4",
  bitrate: 100,
  has_video: true,
  has_audio: true,
  width: 640,
  height: 360,
};
const full = {
  ...video,
  itag: 137,
  has_audio: false,
  width: 1920,
  height: 1080,
};
const ultra = {
  ...full,
  itag: 313,
  mime_type: "video/webm",
  width: 3840,
  height: 2160,
};
const audio = { ...video, itag: 140, mime_type: "audio/mp4", has_video: false };
const opus = { ...audio, itag: 251, mime_type: "audio/webm" };
test("best quality and batch caps pick source tracks and compatible audio", () => {
  const all = [video, full, ultra, audio, opus];
  assert.equal(chooseTracks(all, "best").video.itag, 313);
  assert.equal(chooseTracks(all, "best").audio?.itag, 251);
  assert.equal(chooseTracks(all, "1080").video.itag, 137);
  assert.equal(chooseTracks(all, "720").video.itag, 18);
  assert.equal(chooseTracks([video], "best").audio, undefined);
  assert.equal(chooseTracks([full, ultra, audio], "best").video.itag, 137);
  assert.throws(() =>
    chooseTracks([{ ...full, drm_families: ["protected"] }, audio], "best"),
  );
});
test("watch and short links with playlist context expand the playlist", () => {
  for (const link of [
    "https://youtu.be/abcdefghijk?list=PL123",
    "https://www.youtube.com/watch?v=abcdefghijk&list=PL123",
    "https://youtube.com/playlist?list=PL123",
  ]) {
    assert.deepEqual(parseLink(link), { kind: "playlist", id: "PL123" });
  }
  for (const link of [
    "https://youtu.be/abcdefghijk",
    "https://youtube.com/shorts/abcdefghijk",
    "https://youtube.com/watch?v=abcdefghijk",
  ]) {
    assert.deepEqual(parseLink(link), { kind: "video", id: "abcdefghijk" });
  }
  assert.throws(() =>
    parseLink("https://youtube.com.example.com/watch?v=abcdefghijk"),
  );
});
test("real H.264 and AAC packets survive muxing, seeking, and duration checks", async () => {
  const dir = await mkdtemp(join(tmpdir(), "tubedrawer-test-"));
  const fixture = (name: string) =>
    fileURLToPath(new URL("./fixtures/" + name, import.meta.url));
  try {
    const path = join(dir, "result.mp4");
    await mergeTracks(fixture("video.mp4"), fixture("audio.m4a"), path);
    await validateMedia(path, 3);
    await assert.rejects(validateMedia(path, 60), /duration/);
    await assert.rejects(validateMedia(fixture("video.mp4")), /missing/);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});
