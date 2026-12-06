import { Innertube, Platform, YTNodes, Log } from "youtubei.js";
import { newQuickJSWASMModuleFromVariant } from "quickjs-emscripten-core";
import variant from "@jitl/quickjs-singlefile-cjs-release-sync";
import { SabrStream } from "googlevideo/sabr-stream";
import { buildSabrFormat, Logger } from "googlevideo/utils";
import { startSabrDownload, webStreamSession } from "./sabr.ts";
import { selectHls, youtubeSource } from "./hls.ts";
import { findTracks, type Quality } from "./formats.ts";

Log.setLevel(Log.Level.NONE);
Logger.getInstance().setLogLevels();
// Player expressions run in an isolated VM with no host APIs or file access.
let evaluator: ReturnType<typeof newQuickJSWASMModuleFromVariant> | undefined;
Platform.shim.eval = async ({ output }) => {
  const mod = await (evaluator ??= newQuickJSWASMModuleFromVariant(variant));
  const vm = mod.newContext();
  try {
    vm.runtime.setMemoryLimit(32 * 1024 * 1024);
    const deadline = Date.now() + 1500;
    vm.runtime.setInterruptHandler(() => Date.now() >= deadline);
    const result = vm.evalCode("(function(){" + output + "\n})()");
    if (result.error) {
      result.error.dispose();
      throw new Error("Unable to read the current YouTube player format.");
    }
    try {
      return vm.dump(result.value);
    } finally {
      result.value.dispose();
    }
  } finally {
    vm.dispose();
  }
};

export interface Entry {
  id: string;
  title: string;
  available: boolean;
  duration: string;
}
export async function playlist(id: string) {
  const yt = await Innertube.create({ retrieve_player: false });
  let page = await yt.getPlaylist(id);
  const title = page.info.title ?? "Playlist",
    entries: Entry[] = [];
  for (;;) {
    for (const row of page.items) {
      if (row.is(YTNodes.PlaylistVideo))
        entries.push({
          id: row.id,
          title: row.title.toString(),
          duration: row.duration.text,
          available: row.is_playable,
        });
      else if (row.is(YTNodes.LockupView))
        entries.push({
          id: row.content_id ?? "",
          title: row.metadata?.title?.toString() ?? "Unavailable",
          duration: row.duration.text,
          available:
            ["VIDEO", "SHORT"].includes(row.content_type) && !!row.content_id,
        });
      else if (row.is(YTNodes.ReelItem))
        entries.push({
          id: row.id,
          title: row.title.toString(),
          duration: "",
          available: true,
        });
      else if (row.is(YTNodes.ShortsLockupView)) {
        const id = String(row.on_tap_endpoint.payload.videoId ?? "");
        entries.push({
          id,
          title: row.overlay_metadata.primary_text?.toString() ?? "Short",
          duration: "",
          available: !!id,
        });
      }
    }
    if (!page.has_continuation) break;
    page = await page.getContinuation();
  }
  return { title, entries };
}

export async function inspect(id: string, quality: Quality) {
  const yt = await Innertube.create();
  const info = await yt.getBasicInfo(id);
  if (info.playability_status?.status !== "OK")
    throw new Error(
      info.playability_status?.reason || "This video is unavailable.",
    );
  if (info.basic_info.is_live)
    throw new Error("Live broadcasts cannot be saved yet.");
  const data = info.streaming_data;
  if (!data) throw new Error("YouTube returned no media tracks.");
  const common = {
    title: info.basic_info.title || id,
    author: info.basic_info.author ?? "",
    duration: info.basic_info.duration,
  };
  const plan = findTracks([...data.formats, ...data.adaptive_formats], quality);
  if (data.hls_manifest_url) {
    const audio = data.adaptive_formats
      .filter(
        (f) =>
          f.has_audio &&
          !f.has_video &&
          !f.is_type_otf &&
          !f.drm_families?.length &&
          !f.drm_track_type &&
          (f.url || f.signature_cipher || f.cipher),
      )
      .sort(
        (a, b) =>
          Number(!!b.is_original) - Number(!!a.is_original) ||
          b.bitrate - a.bitrate,
      )[0];
    const hls = await selectHls(
      youtubeSource(data.hls_manifest_url),
      quality,
      plan?.resolution ?? 0,
      audio
        ? async () => {
            const url = new URL(await audio.decipher(yt.session.player));
            if (!url.searchParams.has("cpn"))
              url.searchParams.set("cpn", info.cpn);
            return youtubeSource(url.href);
          }
        : undefined,
    );
    if (hls)
      return {
        ...common,
        hls,
        resolution: hls.resolution,
        extension: "mp4",
        total: 0,
      };
  }
  if (!plan)
    throw new Error(
      "No downloadable video and audio pair matches this quality.",
    );
  const { video, audio } = plan;
  const open = async () => {
    if (
      audio &&
      data.server_abr_streaming_url &&
      !video.url &&
      !video.signature_cipher &&
      !video.cipher
    ) {
      const config =
        info.player_config?.media_common_config.media_ustreamer_request_config
          ?.video_playback_ustreamer_config;
      const endpoint = await yt.session.player?.decipher(
        data.server_abr_streaming_url,
      );
      if (!config || !endpoint)
        throw new Error("YouTube did not provide the streaming configuration.");
      const session = webStreamSession(
        data.server_abr_streaming_url,
        endpoint,
        yt.session.context.client.clientVersion,
      );
      const stream = new SabrStream({
        videoId: id,
        serverAbrStreamingUrl: session.endpoint,
        videoPlaybackUstreamerConfig: config,
        formats: data.adaptive_formats.map(buildSabrFormat),
        clientInfo: {
          clientName: 1,
          clientVersion: session.version,
        },
      });
      return startSabrDownload(stream, {
        videoFormat: buildSabrFormat(video),
        audioFormat: buildSabrFormat(audio),
        isPostLiveDvr: false,
        maxRetries: 1,
      });
    }
    return {
      video: await info.download({
        itag: video.itag,
        type: audio ? "video" : "video+audio",
      }),
      audio: audio
        ? await info.download({ itag: audio.itag, type: "audio" })
        : undefined,
      stop: async () => {},
    };
  };
  const total =
    video.content_length && (!audio || audio.content_length)
      ? video.content_length + (audio?.content_length ?? 0)
      : 0;
  return {
    ...common,
    plan,
    resolution: plan.resolution,
    extension: plan.extension,
    total,
    open,
  };
}
