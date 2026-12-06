import { test } from "node:test";
import assert from "node:assert/strict";
import { parseLink } from "../src/links.ts";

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
