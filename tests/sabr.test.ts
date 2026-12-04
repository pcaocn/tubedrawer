import assert from "node:assert/strict";
import { test } from "node:test";
import { SabrStream } from "googlevideo/sabr-stream";
import { CompositeBuffer, UmpWriter } from "googlevideo/ump";
import { StreamProtectionStatus, UMPPartId } from "googlevideo/protos";
import { buildSabrFormat } from "googlevideo/utils";
import {
  startSabrDownload,
  VerificationRejected,
  webStreamSession,
} from "../engine/src/sabr.ts";
import { verificationRejected } from "../src/types.ts";

const video = buildSabrFormat({
  itag: 137,
  mimeType: "video/mp4",
  qualityLabel: "1080p",
  lastModified: "1",
  bitrate: 100000,
});
const audio = buildSabrFormat({
  itag: 140,
  mimeType: "audio/mp4",
  audioQuality: "AUDIO_QUALITY_MEDIUM",
  lastModified: "1",
  bitrate: 100000,
});

function response(status: number) {
  const body = new CompositeBuffer();
  new UmpWriter(body).write(
    UMPPartId.STREAM_PROTECTION_STATUS,
    StreamProtectionStatus.encode({ status, maxRetries: 10 }).finish(),
  );
  return new Response(Buffer.concat(body.chunks), {
    headers: { "content-type": "application/vnd.yt-ump" },
  });
}

for (const statuses of [[3], [2, 3]]) {
  test(
    `SABR statuses ${statuses.join(", ")} stop both tracks at the first refusal`,
    { timeout: 5000 },
    async () => {
      let requests = 0;
      const stream = new SabrStream({
        videoId: "9CizY2XBcno",
        formats: [video, audio],
        clientInfo: {},
        serverAbrStreamingUrl: "https://example.invalid/videoplayback",
        videoPlaybackUstreamerConfig: "AA==",
        fetchFunction: async () => {
          assert.ok(
            requests < statuses.length,
            "unexpected extra media request",
          );
          return response(statuses[requests++]);
        },
      });
      const tracks = startSabrDownload(stream, {
        videoFormat: video,
        audioFormat: audio,
        isPostLiveDvr: false,
        maxRetries: 1,
      });
      const results = await Promise.allSettled([
        tracks.video.getReader().read(),
        tracks.audio.getReader().read(),
      ]);
      await assert.rejects(tracks.stop(), VerificationRejected);
      assert.deepEqual(
        results.map((r) => r.status),
        ["rejected", "rejected"],
      );
      assert.equal(requests, statuses.length);
    },
  );
}

test("the queue recognizes old and new verification errors and keeps other failures retryable", () => {
  const failure = {
    stage: "Failed",
    error_code: null,
    error: "Stream protection attestation rejected after 10 attempts",
  };
  assert.ok(verificationRejected(failure));
  assert.ok(
    verificationRejected({
      ...failure,
      error_code: "verification_rejected",
      error: null,
    }),
  );
  assert.ok(
    !verificationRejected({
      ...failure,
      error: "Server returned 403 Forbidden",
    }),
  );
  assert.ok(!verificationRejected({ ...failure, stage: "Canceled" }));
});

test("stream URL and request body use the same issued web-player version", () => {
  const raw =
    "https://media.example/videoplayback?c=WEB&sig=original&n=offered";
  const resolved = raw.replace("n=offered", "n=resolved&cver=old");
  const session = webStreamSession(raw, resolved, "current");
  const endpoint = new URL(session.endpoint);
  assert.equal(endpoint.searchParams.get("cver"), "current");
  assert.equal(session.version, "current");
  assert.equal(endpoint.searchParams.get("n"), "resolved");
  assert.equal(endpoint.searchParams.get("sig"), "original");
  for (const signed of ["sparams", "lsparams"]) {
    const issued = webStreamSession(
      raw + "&cver=issued&" + signed + "=cver",
      resolved,
      "current",
    );
    assert.equal(new URL(issued.endpoint).searchParams.get("cver"), "issued");
    assert.equal(issued.version, "issued");
    const absent = webStreamSession(
      raw + "&" + signed + "=cver",
      resolved,
      "current",
    );
    assert.equal(new URL(absent.endpoint).searchParams.has("cver"), false);
  }
});
