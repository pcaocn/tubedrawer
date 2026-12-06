export interface Track {
  itag: number;
  mime_type: string;
  has_video: boolean;
  has_audio: boolean;
  bitrate: number;
  height?: number;
  width?: number;
  fps?: number;
  is_original?: boolean;
  is_type_otf?: boolean;
  drm_families?: string[];
  drm_track_type?: string;
}
export type Quality = "best" | "1080" | "720";
export function findTracks<T extends Track>(formats: T[], quality: Quality) {
  const ceiling = quality === "best" ? Infinity : Number(quality);
  const tracks = formats.filter(
    (f) => !f.is_type_otf && !f.drm_families?.length && !f.drm_track_type,
  );
  // YouTube assigns portrait video quality labels by the short dimension.
  const size = (f: T) => Math.min(f.width ?? Infinity, f.height ?? 0);
  const videos = tracks
    .filter(
      (f) =>
        f.has_video &&
        size(f) <= ceiling &&
        /video\/(mp4|webm)/.test(f.mime_type),
    )
    .sort(
      (a, b) =>
        size(b) - size(a) ||
        (b.fps ?? 0) - (a.fps ?? 0) ||
        (a.mime_type === b.mime_type ? b.bitrate - a.bitrate : 0) ||
        Number(b.has_audio) - Number(a.has_audio) ||
        a.itag - b.itag,
    );
  for (const video of videos) {
    const extension = video.mime_type.startsWith("video/webm") ? "webm" : "mp4";
    if (video.has_audio)
      return { video, audio: undefined, extension, resolution: size(video) };
    const audio = tracks
      .filter(
        (f) =>
          f.has_audio &&
          !f.has_video &&
          f.mime_type.startsWith("audio/" + extension),
      )
      .sort(
        (a, b) =>
          Number(Boolean(b.is_original)) - Number(Boolean(a.is_original)) ||
          b.bitrate - a.bitrate,
      )[0];
    if (audio) return { video, audio, extension, resolution: size(video) };
  }
  return undefined;
}
export function chooseTracks<T extends Track>(formats: T[], quality: Quality) {
  const pair = findTracks(formats, quality);
  if (!pair)
    throw new Error(
      "No downloadable video and audio pair matches this quality.",
    );
  return pair;
}
