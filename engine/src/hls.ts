import {
  ALL_FORMATS,
  HLS,
  HLS_FORMATS,
  Input,
  UrlSource,
  type PathedSource,
} from "mediabunny";
import { muxTracks } from "./media.ts";
import type { Quality } from "./formats.ts";

// The player supplies the starting URL. Apply the same origin restrictions
// to child playlists, segments, and redirect targets.
async function mediaFetch(
  request: RequestInfo | URL,
  init?: RequestInit,
): Promise<Response> {
  let current = new Request(request, init);
  for (let hop = 0; hop <= 5; hop++) {
    const url = new URL(current.url);
    if (
      url.protocol !== "https:" ||
      url.username ||
      url.password ||
      url.port ||
      !/(^|\.)(googlevideo\.com|youtube\.com)$/.test(url.hostname)
    ) {
      throw new Error("Unexpected media host in YouTube playlist.");
    }
    const response = await fetch(current, { redirect: "manual" });
    if (![301, 302, 303, 307, 308].includes(response.status)) return response;
    const next = response.headers.get("location");
    await response.body?.cancel();
    if (!next) throw new Error("Media redirect has no destination.");
    current = new Request(new URL(next, url), {
      method: current.method,
      headers: current.headers,
      signal: current.signal,
    });
  }
  throw new Error("Too many media redirects.");
}

export function youtubeSource(url: string) {
  return new UrlSource(url, { fetchFn: mediaFetch, getRetryDelay: () => null });
}

export async function selectHls(
  source: PathedSource,
  quality: Quality,
  minimumResolution: number,
  separateAudio?: () => Promise<PathedSource>,
) {
  const input = new Input({
    source,
    formats: HLS_FORMATS,
    formatOptions: { hls: { offsetTimestampsByDateTime: false } },
  });
  let other: Input | undefined;
  const dispose = () => {
    input.dispose();
    other?.dispose();
  };
  let selected = false;
  try {
    if ((await input.getFormat()) !== HLS)
      throw new Error("Expected an HLS playlist.");
    const ceiling = quality === "best" ? Infinity : Number(quality);
    const videos = await input.getVideoTracks({
      sortBy: async (v) => [
        -Math.min(await v.getDisplayWidth(), await v.getDisplayHeight()),
        -((await v.getBitrate()) ?? 0),
      ],
    });
    for (const video of videos) {
      const resolution = Math.min(
        await video.getDisplayWidth(),
        await video.getDisplayHeight(),
      );
      if (
        resolution > ceiling ||
        resolution < minimumResolution ||
        !resolution ||
        (await video.isLive())
      )
        continue;
      const linked = await video.getPairableAudioTracks({
        sortBy: async (a) => {
          const d = await a.getDisposition();
          return [
            -Number(d.original),
            -Number(d.default),
            -((await a.getBitrate()) ?? 0),
          ];
        },
      });
      let audio = linked.at(0);
      if (!audio && separateAudio) {
        other ??= new Input({
          source: await separateAudio(),
          formats: ALL_FORMATS,
        });
        audio = (await other.getPrimaryAudioTrack()) ?? undefined;
      }
      if (!audio || (await audio.isLive())) continue;
      selected = true;
      return {
        resolution,
        dispose,
        write: (path: string, progress: (n: number) => void) =>
          muxTracks(video, audio, path, progress),
      };
    }
    return undefined;
  } finally {
    if (!selected) dispose();
  }
}
