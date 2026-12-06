import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { save } from "@tauri-apps/plugin-dialog";
import { Sheet } from "./Sheet";
import type { DownloadFormat, Job } from "./types";

interface CombineResult {
  converted: number;
  bitrate_kbps: number | null;
}

export function CombineSheet({ jobs, folder, close }: {
  jobs: Job[];
  folder: string;
  close: () => void;
}) {
  const [format, setFormat] = useState<DownloadFormat>(() =>
    jobs.filter(j => j.format === "mp4").length >= 2 ? "mp4" : "mp3");
  const audio = format === "mp3";
  const eligible = jobs.filter(j => j.format === format);
  const [order, setOrder] = useState<string[]>([]);
  const [fetchMatching, setFetchMatching] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [saved, setSaved] = useState("");
  const [result, setResult] = useState<CombineResult>();
  const available = new Map(eligible.map(job => [job.id, job]));
  const selected = order.filter(id => available.has(id));
  const ordered = [...selected.map(id => available.get(id)!), ...eligible.filter(job => !selected.includes(job.id))];

  function move(index: number, step: number) {
    const next = [...selected];
    [next[index], next[index + step]] = [next[index + step], next[index]];
    setOrder(next);
  }

  async function combine() {
    setError("");
    setBusy(true);
    try {
      const destination = await save({
        title: audio ? "Save combined audio" : "Save combined video", defaultPath: folder + "/Combined." + format,
        filters: [{ name: audio ? "MP3 audio" : "MP4 video", extensions: [format] }],
      });
      if (!destination) return;
      setResult(await invoke<CombineResult>("combine_completed", { ids: selected, destination, fetchMatching: !audio && fetchMatching }));
      setSaved(destination);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Sheet title={audio ? "Combine MP3s" : "Combine videos"} close={close} busy={busy}>
      {saved ? <p role="status" className="export-path">Saved to {saved}
        {audio && result && <><br />{result.converted ? `${result.converted} ${result.converted === 1 ? "track was" : "tracks were"} converted at ${result.bitrate_kbps} kb/s.` : "All MP3 tracks were copied without re-encoding."}</>}</p> : <>
        {jobs.some(j => j.format !== format) && <select aria-label="Files to combine" value={format} disabled={busy}
          onChange={e => { setFormat(e.target.value as DownloadFormat); setOrder([]); setError(""); }}>
          <option value="mp4">MP4 video</option><option value="mp3">MP3 audio</option>
        </select>}
        <p>{audio ? "Select MP3s in playback order. Compatible tracks are copied. Tracks that need a different sample rate or channel count use the highest bitrate in your selection." :
          "Select videos in playback order. FFmpeg copies their existing video and audio tracks."}</p>
        <div className="entries combine-entries">
          {ordered.map((job, index) => {
            const checked = index < selected.length;
            return <div className="combine-row" key={job.id}>
              <label>
                <input type="checkbox" checked={checked} disabled={busy}
                  onChange={() => setOrder(checked ? selected.filter(id => id !== job.id) : [...selected, job.id])} />
                <span>{checked && (index + 1) + ". "}{job.title}</span>
              </label>
              {checked && <>
                <button disabled={busy || index === 0} onClick={() => move(index, -1)}
                  aria-label={`Move ${job.title} earlier`}>↑</button>
                <button disabled={busy || index === selected.length - 1} onClick={() => move(index, 1)}
                  aria-label={`Move ${job.title} later`}>↓</button>
              </>}
            </div>;
          })}
        </div>
        {!audio && <label><input type="checkbox" checked={fetchMatching} disabled={busy}
          onChange={e => setFetchMatching(e.target.checked)} /> Fetch matching video tracks from YouTube if needed</label>}
        {error && <p role="alert" className="export-error">{error}</p>}
        <div className="sheet-foot">
          <small>{selected.length} selected</small>
          <button className="primary" disabled={busy || selected.length < 2} onClick={() => void combine()}>
            {busy ? (!audio && fetchMatching ? "Preparing tracks and combining…" : "Combining…") : `Save combined ${format.toUpperCase()}…`}
          </button>
        </div>
      </>}
    </Sheet>
  );
}
