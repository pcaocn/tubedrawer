import { useCallback, useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open as chooseDirectory } from "@tauri-apps/plugin-dialog";
import { readText } from "@tauri-apps/plugin-clipboard-manager";
import { parseLink } from "./links";
import { Icon } from "./Icon";
import { Sheet } from "./Sheet";
import { OutputPanel } from "./OutputPanel";
import { CombineSheet } from "./CombineSheet";
import { PlaylistSheet } from "./PlaylistSheet";
import {
  byteSize,
  jobError,
  type Job,
  type Settings,
  type Snapshot,
  type Appearance,
  type DownloadFormat,
} from "./types";
import "./style.css";

interface ToolStatus { brew: boolean; missing: string[] }

function App() {
  const [tools, setTools] = useState<ToolStatus>();
  const [installing, setInstalling] = useState<"ffmpeg" | "tools" | null>(null);
  const [format, setFormat] = useState<DownloadFormat>("mp4");
  const [combineOpen, setCombineOpen] = useState(false);
  const [snap, setSnap] = useState<Snapshot>(),
    [view, setView] = useState<"Downloads" | "Completed">("Downloads");
  const [prefs, setPrefs] = useState(false),
    [themeMenu, setThemeMenu] = useState(false);
  const [lists, setLists] = useState<{ id: string; format: DownloadFormat }[]>([]);
  const [error, setError] = useState(""),
    [drag, setDrag] = useState(false);
  const report = (e: unknown) => setError(String(e));
  const refreshTools = useCallback(async () => {
    const status = await invoke<ToolStatus>("download_tools");
    setTools(status);
    return status;
  }, []);
  useEffect(() => {
    const check = () => { void refreshTools().catch(report); };
    void refreshTools().then(async status => {
      if (status.brew && status.missing.includes("ffmpeg")) {
        setInstalling("ffmpeg");
        try {
          setTools(await invoke<ToolStatus>("install_download_tools", { ffmpegOnly: true }));
        } finally {
          setInstalling(null);
        }
      }
    }).catch(report);
    window.addEventListener("focus", check);
    return () => window.removeEventListener("focus", check);
  }, [refreshTools]);
  async function installTools() {
    setInstalling("tools");
    setError("");
    try {
      setTools(await invoke<ToolStatus>("install_download_tools"));
    } catch (e) {
      report(e);
    } finally {
      setInstalling(null);
    }
  }
  const call = (cmd: string, args?: Record<string, unknown>) => {
    void invoke(cmd, args).catch(report);
  };
  useEffect(() => {
    let alive = true,
      pending = false,
      again = false;
    async function refresh() {
      if (pending) {
        again = true;
        return;
      }
      pending = true;
      try {
        do {
          again = false;
          const s = await invoke<Snapshot>("snapshot");
          if (alive) setSnap(s);
        } while (alive && again);
      } catch (e) {
        if (alive) report(e);
      } finally {
        pending = false;
      }
    }
    const subs = [
      listen("queue-changed", () => void refresh()),
      listen("show-settings", () => setPrefs(true)),
    ];
    Promise.all(subs)
      .then(() => refresh())
      .catch(report);
    return () => {
      alive = false;
      for (const sub of subs) void sub.then((off) => off());
    };
  }, []);
  const appearance = snap?.settings.appearance ?? "system";
  useEffect(() => {
    document.documentElement.dataset.theme = appearance;
    void getCurrentWindow()
      .setTheme(appearance === "system" ? null : appearance)
      .catch(report);
  }, [appearance]);
  const save = (patch: Partial<Settings>) => {
    if (snap) call("settings", { prefs: { ...snap.settings, ...patch } });
  };
  const intake = useCallback(
    async (text: string) => {
      await refreshTools();
      const sources = text.split(/\s+/).filter((t) => t && !t.startsWith("#"));
      if (!sources.length) {
        setError("Copy a YouTube video or playlist link first.");
        return;
      }
      const videos: string[] = [],
        playlists: string[] = [],
        invalid: string[] = [];
      for (const link of sources) {
        try {
          const item = parseLink(link);
          if (item.kind === "video") videos.push(item.id);
          else playlists.push(item.id);
        } catch {
          invalid.push(link);
        }
      }
      setView("Downloads");
      setError(
        invalid.length ? "Unrecognized link: " + invalid.join(", ") : "",
      );
      if (playlists.length) setLists((l) => [...l, ...playlists.map(id => ({id, format}))]);
      if (videos.length) await invoke("enqueue", { videos, format });
    },
    [refreshTools, format],
  );
  useEffect(() => {
    const pasted = (e: ClipboardEvent) => {
      if (
        document.querySelector("dialog[open]") ||
        (e.target instanceof Element &&
          e.target.closest("input,textarea,[contenteditable=true]"))
      )
        return;
      const text = e.clipboardData?.getData("text/plain");
      if (text) {
        e.preventDefault();
        void intake(text).catch(report);
      }
    };
    window.addEventListener("paste", pasted);
    return () => window.removeEventListener("paste", pasted);
  }, [intake]);
  const all = snap?.jobs ?? [],
    done = all.filter((j) => j.stage === "Completed").reverse();
  const mp3Count = done.filter(j => j.format === "mp3").length;
  const canCombineAudio = mp3Count >= 2;
  const canCombineVideo = done.length - mp3Count >= 2;
  const combineLabel = canCombineAudio && canCombineVideo ? "Combine files…"
    : mp3Count > 0 && !canCombineVideo ? "Combine MP3s…" : "Combine videos…";
  const activeResolutions = [...new Set(all
    .filter(j => ["Downloading", "Merging", "Validating", "Publishing"].includes(j.stage) && j.resolution > 0)
    .map(j => j.resolution))].sort((a, b) => b - a);
  const groups =
    view === "Downloads"
      ? [
          {
            name: "In progress",
            jobs: all.filter(
              (j) =>
                !["Completed", "Failed", "Canceled", "Interrupted"].includes(
                  j.stage,
                ),
            ),
          },
          {
            name: "Needs attention",
            jobs: all
              .filter((j) =>
                ["Failed", "Canceled", "Interrupted"].includes(j.stage),
              )
              .reverse(),
          },
        ]
      : [{ name: "", jobs: done }];
  const [systemDark, setSystemDark] = useState(
    () => window.matchMedia("(prefers-color-scheme: dark)").matches,
  );
  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const sync = () => setSystemDark(media.matches);
    media.addEventListener("change", sync);
    sync();
    return () => media.removeEventListener("change", sync);
  }, []);
  const dark = appearance === "dark" || (appearance === "system" && systemDark);
  return (
    <div
      className={"app" + (drag ? " dragging" : "")}
      onDragOver={(e) => {
        e.preventDefault();
        setDrag(true);
      }}
      onDragLeave={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node)) setDrag(false);
      }}
      onDrop={(e) => {
        e.preventDefault();
        setDrag(false);
        if (!prefs && !lists.length)
          void intake(
            e.dataTransfer.getData("text/uri-list") ||
              e.dataTransfer.getData("text/plain"),
          ).catch(report);
      }}
    >
      <aside>
        <div className="brand">
          <span>
            <Icon name="tray" size={24} />
          </span>
          TubeDrawer
        </div>
        <nav>
          {(["Downloads", "Completed"] as const).map((label, i) => (
            <button
              key={label}
              className={view === label ? "selected" : ""}
              onClick={() => setView(label)}
            >
              <Icon name={i ? "done" : "tray"} />
              {label}
            </button>
          ))}
        </nav>
        <button className="prefs" onClick={() => setPrefs(true)}>
          <Icon name="gear" />
          Settings
        </button>
      </aside>
      <main>
        <header>
          <h1>{view}</h1>
          {view === "Downloads" && activeResolutions.length > 0 && (
            <small title="Active download resolution">
              {activeResolutions.map(height => height + "p").join(" / ")}
            </small>
          )}
          <div className="actions">
            {view === "Completed" && done.length > 0 && (
              <button disabled={(!canCombineAudio && !canCombineVideo) || !tools || tools.missing.includes("ffmpeg")}
                onClick={() => setCombineOpen(true)}>{combineLabel}</button>
            )}
            <div className="appearance"
              onBlur={e => {
                if (!e.currentTarget.contains(e.relatedTarget)) setThemeMenu(false);
              }}
              onKeyDown={e => {
                if (themeMenu && e.key === "Escape") {
                  setThemeMenu(false);
                  e.currentTarget.querySelector("button")?.focus();
                }
              }}>
              <button
                aria-label="Appearance options"
                title={`Appearance · ${appearance}`}
                aria-controls="appearance-options"
                aria-expanded={themeMenu}
                onClick={() => setThemeMenu(!themeMenu)}
              >
                <Icon name={dark ? "moon" : "sun"} size={16} />
              </button>
              {themeMenu && (
                <div id="appearance-options" className="appearance-menu" role="group" aria-label="Appearance">
                  {(["system", "light", "dark"] as Appearance[]).map((a) => (
                    <button
                      key={a}
                      aria-pressed={appearance === a}
                      onClick={() => {
                        save({ appearance: a });
                        setThemeMenu(false);
                      }}
                    >
                      {a === appearance ? "✓ " : ""}
                      {a[0].toUpperCase() + a.slice(1)}
                    </button>
                  ))}
                </div>
              )}
            </div>
            {view === "Downloads" && <select aria-label="Download format" value={format}
              onChange={e => setFormat(e.target.value as DownloadFormat)}>
              <option value="mp4">MP4 video</option>
              <option value="mp3">MP3 audio</option>
            </select>}
            <button
              className="primary"
              title={`Paste link as ${format.toUpperCase()}`}
              onClick={() => void readText().then(intake).catch(report)}
            >
              <Icon name="paste" size={15} />
              {view === "Completed" && format === "mp3" ? "Paste MP3 Link" : "Paste Link"}
            </button>
          </div>
        </header>
        {!!tools?.missing.length && (
          <section className="tool-setup" aria-label="Download tools">
            <b>{installing === "ffmpeg" ? "Installing FFmpeg with Homebrew…" : installing ? "Installing download tools…" : "Download tools needed"}</b>
            <p>{tools.brew
              ? <><code>brew install {installing === "ffmpeg" ? "ffmpeg" : tools.missing.join(" ")}</code></>
              : "Install Homebrew, then check again to set up the download tools."}</p>
            <button className="primary" disabled={!!installing} onClick={() => tools.brew
              ? void installTools()
              : call("homebrew_website")}>
              {tools.brew ? "Install with Homebrew" : "Get Homebrew"}
            </button>
            <button disabled={!!installing} onClick={() => void refreshTools().catch(report)}>Check again</button>
          </section>
        )}
        {error && (
          <div role="alert" className="error">
            {error}
            <button
              className="icon"
              aria-label="Dismiss"
              onClick={() => setError("")}
            >
              <Icon name="cancel" size={14} />
            </button>
          </div>
        )}
        <div className="content">
          {groups.every((g) => !g.jobs.length) && (
            <div className="empty">
              <div className="empty-icon">
                <Icon name={view === "Downloads" ? "tray" : "done"} size={34} />
              </div>
              <h2>
                {view === "Downloads"
                  ? "Paste a YouTube link"
                  : "No completed downloads"}
              </h2>
              {view === "Downloads" && (
                <p>Press ⌘V or drop a video or playlist link here.</p>
              )}
            </div>
          )}
          {groups
            .filter((g) => g.jobs.length)
            .map((g) => (
              <section key={g.name}>
                {g.name && <h2>{g.name}</h2>}
                {g.jobs.map((j) => (
                  <Row key={j.id} job={j} call={call} />
                ))}
              </section>
            ))}
        </div>
        <footer>
          <button
            className="plain"
            onClick={() => call("open_item", { id: null, reveal: false })}
          >
            <Icon name="folder" size={15} />
            {snap?.settings.folder.split("/").pop() || "Downloads"}
          </button>
        </footer>
      </main>
      {snap?.settings.terminal_enabled && <OutputPanel />}
      {combineOpen && snap && <CombineSheet jobs={done} folder={snap.settings.folder}
        close={() => setCombineOpen(false)} />}
      {prefs && snap && (
        <Sheet title="Settings" close={() => setPrefs(false)}>
          <div className="pref-row">
            <div>
              <b>Download engine</b>
              <small>{tools ? (tools.missing.length ? "Setup required" : "yt-dlp is ready") : "Checking…"}</small>
            </div>
            <button onClick={() => { setPrefs(false); void refreshTools().catch(report); }}>Check tools</button>
          </div>
          <div className="pref-row">
            <div>
              <b>Download folder</b>
              <small>{snap.settings.folder}</small>
            </div>
            <button
              onClick={() =>
                void chooseDirectory({ directory: true, multiple: false })
                  .then((p) => {
                    if (typeof p === "string") save({ folder: p });
                  })
                  .catch(report)
              }
            >
              Choose Folder…
            </button>
          </div>
          <div className="pref-row">
            <b>Simultaneous downloads</b>
            <div className="segments">
              {[1, 2, 3].map((n) => (
                <button
                  aria-pressed={snap.settings.limit === n}
                  key={n}
                  onClick={() => save({ limit: n })}
                >
                  {n}
                </button>
              ))}
            </div>
          </div>
          <label className="pref-row">
            <b>Enable Terminal</b>
            <input
              type="checkbox"
              checked={snap.settings.terminal_enabled}
              onChange={e => save({ terminal_enabled: e.currentTarget.checked })}
            />
          </label>
        </Sheet>
      )}
      {lists[0] && tools?.missing.length === 0 && !prefs && (
        <PlaylistSheet
          key={lists[0].id}
          id={lists[0].id}
          format={lists[0].format}
          onClose={() => setLists((p) => p.slice(1))}
          onDownload={(videos) => invoke("enqueue", { videos, format: lists[0].format })}
        />
      )}
    </div>
  );
}

function Row({
  job: j,
  call,
}: {
  job: Job;
  call: (cmd: string, args?: Record<string, unknown>) => void;
}) {
  const complete = j.stage === "Completed",
    stopped = ["Failed", "Interrupted", "Canceled"].includes(j.stage),
    down = j.stage === "Downloading";
  // Use the percentage printed by yt-dlp. Some progress lines only report bytes.
  const match = j.progress_text?.match(/^\s*(\d+(?:\.\d+)?)%/);
  const percent = match ? Number(match[1]) : undefined;
  const error = jobError(j);
  const label = complete ? "Reveal in Finder" : stopped ? "Retry" : "Cancel";
  return (
    <article
      onDoubleClick={() => {
        if (complete) call("open_item", { id: j.id, reveal: false });
      }}
    >
      <div className="thumb">
        <Icon name="play" />
        <img
          src={"https://i.ytimg.com/vi/" + j.video + "/mqdefault.jpg"}
          alt=""
          loading="lazy"
          onError={(e) => {
            e.currentTarget.hidden = true;
          }}
        />
      </div>
      <div className="details">
        <b title={j.title}>{j.title}</b>
        <small>
          {[
            j.author,
            j.resolution ? j.resolution + "p" : "",
            j.extension.toUpperCase(),
            complete && j.bytes ? byteSize(j.bytes) : "",
          ]
            .filter(Boolean)
            .join(" · ")}
        </small>
        {down && <progress aria-label="Track download progress" max="100" value={percent} />}
        {!complete && (
          <span className={error ? "status failed" : "status"}>
            {error ||
              (down
                ? [j.track, j.progress_text?.trim() || "Downloading…"].filter(Boolean).join(" · ")
                : j.stage)}
          </span>
        )}
      </div>
      <button
        className="icon"
        title={label}
        aria-label={label + " " + j.title}
        onClick={() =>
          call(
            complete ? "open_item" : stopped ? "retry" : "cancel",
            complete ? { id: j.id, reveal: true } : { id: j.id },
          )
        }
      >
        <Icon name={complete ? "folder" : stopped ? "retry" : "cancel"} />
      </button>
      {(complete || j.stage === "Failed") && (
        <button
          className="icon"
          title={complete ? "Remove from history (keeps the file)" : "Remove from queue"}
          aria-label={`Remove ${j.title} from ${complete ? "history" : "queue"}`}
          onClick={() => call("remove_record", { id: j.id })}
        >
          <Icon name="trash" />
        </button>
      )}
    </article>
  );
}

createRoot(document.getElementById("root")!).render(<App />);
