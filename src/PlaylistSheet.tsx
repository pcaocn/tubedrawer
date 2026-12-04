import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Sheet } from "./Sheet";
import { qualities, type Playlist, type Quality } from "./types";
export function PlaylistSheet({
  id,
  initial,
  onClose,
  onDownload,
}: {
  id: string;
  initial: Quality;
  onClose: () => void;
  onDownload: (ids: string[], quality: Quality) => Promise<void>;
}) {
  const [data, setData] = useState<Playlist>(),
    [selected, setSelected] = useState<Set<number>>(new Set()),
    [quality, setQuality] = useState(initial);
  const [error, setError] = useState(""),
    [attempt, setAttempt] = useState(0),
    [busy, setBusy] = useState(false);
  useEffect(() => {
    let current = true;
    setError("");
    invoke<Playlist>("playlist", { id })
      .then((p) => {
        if (current) {
          setData(p);
          setSelected(
            new Set(p.entries.flatMap((e, i) => (e.available ? [i] : []))),
          );
        }
      })
      .catch((e) => {
        if (current) setError(String(e));
      });
    return () => {
      current = false;
    };
  }, [id, attempt]);
  async function confirm() {
    setBusy(true);
    try {
      await onDownload(
        data!.entries.filter((_, i) => selected.has(i)).map((e) => e.id),
        quality,
      );
      onClose();
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  }
  return (
    <Sheet title={data?.title || "Playlist"} close={onClose}>
      {error && (
        <p role="alert">
          {error}{" "}
          {!data && (
            <button onClick={() => setAttempt(attempt + 1)}>Retry</button>
          )}
        </p>
      )}
      {!data && !error && <p role="status">Reading playlist…</p>}
      {data && (
        <>
          <div className="list-tools">
            <button
              onClick={() =>
                setSelected(
                  new Set(
                    data.entries.flatMap((e, i) => (e.available ? [i] : [])),
                  ),
                )
              }
            >
              Select all
            </button>
            <button onClick={() => setSelected(new Set())}>Deselect all</button>
          </div>
          <div className="entries">
            {data.entries.map((e, i) => (
              <label key={i}>
                <input
                  type="checkbox"
                  disabled={!e.available}
                  checked={selected.has(i)}
                  onChange={() => {
                    const s = new Set(selected);
                    if (s.has(i)) s.delete(i);
                    else s.add(i);
                    setSelected(s);
                  }}
                />
                <span>{e.title}</span>
                <small>{e.available ? e.duration : "Unavailable"}</small>
              </label>
            ))}
          </div>
          <div className="sheet-foot">
            <select
              aria-label="Playlist quality"
              value={quality}
              onChange={(e) => setQuality(e.target.value as Quality)}
            >
              {Object.entries(qualities).map(([v, t]) => (
                <option key={v} value={v}>
                  {t}
                </option>
              ))}
            </select>
            <button
              className="primary"
              disabled={!selected.size || busy}
              onClick={() => void confirm()}
            >
              Download {selected.size}{" "}
              {selected.size === 1 ? "video" : "videos"}
            </button>
          </div>
        </>
      )}
    </Sheet>
  );
}
