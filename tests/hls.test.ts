import assert from "node:assert/strict";
import { test } from "node:test";
import { createServer } from "node:http";
import { once } from "node:events";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { UrlSource } from "mediabunny";
import { selectHls } from "../engine/src/hls.ts";
import { validateMedia } from "../engine/src/media.ts";

test("HLS VOD joins multiple video fragments with playlist audio or a separate HTTP audio track", async () => {
  const temp = await mkdtemp(join(tmpdir(), "tubedrawer-hls-"));
  const files: Record<string, Buffer | string> = {
    "/master.m3u8":
      '#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="a",NAME="Original",DEFAULT=YES,AUTOSELECT=YES,URI="audio.m3u8"\n#EXT-X-STREAM-INF:BANDWIDTH=100000,RESOLUTION=96x64,CODECS="avc1.42e01e,mp4a.40.2",AUDIO="a"\nvideo.m3u8\n',
    "/video.m3u8": await readFile(
      new URL("./fixtures/hls/video.m3u8", import.meta.url),
    ),
    "/video.mpegts": await readFile(
      new URL("./fixtures/hls/video.mpegts", import.meta.url),
    ),
    "/audio.m3u8":
      "#EXTM3U\n#EXT-X-TARGETDURATION:3\n#EXTINF:3,\na1.m4a\n#EXT-X-ENDLIST\n",
    "/a1.m4a": await readFile(new URL("./fixtures/audio.m4a", import.meta.url)),
  };
  const server = createServer((req, res) => {
    const file = files[req.url ?? ""];
    if (!file) {
      res.writeHead(404).end();
      return;
    }
    const data = Buffer.from(file);
    const range = /^bytes=(\d+)-(\d*)$/.exec(req.headers.range ?? "");
    const start = range ? Number(range[1]) : 0;
    const end = range?.[2]
      ? Math.min(data.length - 1, Number(range[2]))
      : data.length - 1;
    if (start > end) {
      res.writeHead(416).end();
      return;
    }
    res
      .writeHead(range ? 206 : 200, {
        "Accept-Ranges": "bytes",
        "Content-Length": end - start + 1,
        ...(range
          ? { "Content-Range": `bytes ${start}-${end}/${data.length}` }
          : {}),
      })
      .end(data.subarray(start, end + 1));
  });
  server.listen(0, "127.0.0.1");
  try {
    await once(server, "listening");
    const address = server.address();
    assert(address && typeof address === "object");
    const source = (path: string) =>
      new UrlSource(`http://127.0.0.1:${address.port}/${path}`, {
        getRetryDelay: () => null,
      });
    for (const name of ["master.m3u8", "video.m3u8"]) {
      const hls = await selectHls(
        source(name),
        "best",
        0,
        name === "video.m3u8" ? async () => source("a1.m4a") : undefined,
      );
      assert.ok(hls);
      try {
        assert.equal(hls.resolution, 64);
        let bytes = 0;
        const output = join(temp, name + ".mp4");
        await hls.write(output, (n) => {
          bytes += n;
        });
        assert.ok(bytes > 0);
        await validateMedia(output, 3);
      } finally {
        hls.dispose();
      }
    }
    assert.equal(
      await selectHls(source("master.m3u8"), "best", 1080),
      undefined,
    );
  } finally {
    server.closeAllConnections();
    await new Promise<void>((resolve) => server.close(() => resolve()));
    await rm(temp, { recursive: true, force: true });
  }
});
