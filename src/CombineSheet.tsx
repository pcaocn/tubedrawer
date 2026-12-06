import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { save } from "@tauri-apps/plugin-dialog";
import { Sheet } from "./Sheet";
import type { Job } from "./types";

export function CombineSheet({ jobs, folder, close }: {
  jobs: Job[];
  folder: string;
  close: () => void;
}) {
  const [order, setOrder] = useState<string[]>([]);
  const [fetchMatching, setFetchMatching] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [saved, setSaved] = useState("");
  const available = new Map(jobs.map(job => [job.id, job]));
  const selected = order.filter(id => available.has(id));
  const ordered = [...selected.map(id => available.get(id)!), ...jobs.filter(job => !selected.includes(job.id))];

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
        title: "Save combined video", defaultPath: folder + "/Combined.mp4",
        filters: [{ name: "MP4 video", extensions: ["mp4"] }],
      });
      if (!destination) return;
      await invoke("combine_completed", { ids: selected, destination, fetchMatching });
      setSaved(destination);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Sheet title="Combine videos" close={close} busy={busy}>
      {saved ? <p role="status" className="export-path">Saved to {saved}</p> : <>
        <p>Select videos in playback order. FFmpeg copies their existing video and audio tracks.</p>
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
        <label><input type="checkbox" checked={fetchMatching} disabled={busy}
          onChange={e => setFetchMatching(e.target.checked)} /> Fetch matching video tracks from YouTube if needed</label>
        {error && <p role="alert" className="export-error">{error}</p>}
        <div className="sheet-foot">
          <small>{selected.length} selected</small>
          <button className="primary" disabled={busy || selected.length < 2} onClick={() => void combine()}>
            {busy ? (fetchMatching ? "Preparing tracks and combining…" : "Combining…") : "Save combined MP4…"}
          </button>
        </div>
      </>}
    </Sheet>
  );
}
