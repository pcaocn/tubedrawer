import { Innertube, Log, YTNodes } from "youtubei.js";

Log.setLevel(Log.Level.NONE);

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
