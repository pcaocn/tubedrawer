import { useCallback, useEffect, useState, useRef } from "react";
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
import { PlaylistSheet } from "./PlaylistSheet";
import {
  qualities,
  byteSize,
  jobError,
  type Job,
  type Settings,
  type Snapshot,
  type Appearance,
  type Quality,
} from "./types";
import "./style.css";

interface ToolStatus { brew: boolean; missing: string[] }

function App() {
  const [tools, setTools] = useState<ToolStatus>();
  const [installing, setInstalling] = useState(false);
  const [snap, setSnap] = useState<Snapshot>(),
    [view, setView] = useState<"Downloads" | "Completed">("Downloads");
  const [prefs, setPrefs] = useState(false),
    [themeMenu, setThemeMenu] = useState(false),
    [query, setQuery] = useState("");
  const [quality, setQuality] = useState<Quality>("best"),
    [lists, setLists] = useState<{ id: string; quality: Quality }[]>([]);
  const [error, setError] = useState(""),
    [drag, setDrag] = useState(false);
  const report = (e: unknown) => setError(String(e));
  const refreshTools = useCallback(async () => {
    const status = await invoke<ToolStatus>("download_tools");
    setTools(status);
  }, []);
  useEffect(() => {
    const check = () => { void refreshTools().catch(report); };
    check();
    window.addEventListener("focus", check);
    return () => window.removeEventListener("focus", check);
  }, [refreshTools]);
  async function installTools() {
    setInstalling(true);
    setError("");
    try {
      setTools(await invoke<ToolStatus>("install_download_tools"));
    } catch (e) {
      report(e);
    } finally {
      setInstalling(false);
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
        playlists: { id: string; quality: Quality }[] = [],
        invalid: string[] = [];
      for (const link of sources) {
        try {
          const item = parseLink(link);
          if (item.kind === "video") videos.push(item.id);
          else playlists.push({ id: item.id, quality });
        } catch {
          invalid.push(link);
        }
      }
      setQuality("best");
      setView("Downloads");
      setError(
        invalid.length ? "Unrecognized link: " + invalid.join(", ") : "",
      );
      if (playlists.length) setLists((l) => [...l, ...playlists]);
      if (videos.length) await invoke("enqueue", { videos, quality });
    },
    [quality, refreshTools],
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
  const today = new Date().toDateString();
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
          {
            name: "Completed today",
            jobs: done.filter(
              (j) =>
                new Date((j.finished ?? 0) * 1000).toDateString() === today,
            ),
          },
        ]
      : [
          {
            name: "",
            jobs: done.filter((j) =>
              (j.title + " " + j.author)
                .toLowerCase()
                .includes(query.toLowerCase()),
            ),
          },
        ];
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
  const nextAppearance = dark ? "light" : "dark";
  const toggleLabel = `Switch to ${nextAppearance} appearance`;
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
          <div className="actions">
            <div className="appearance">
              <button
                aria-label={toggleLabel}
                title={toggleLabel}
                onClick={() => save({ appearance: nextAppearance })}
              >
                <Icon name={dark ? "moon" : "sun"} size={16} />
              </button>
              <button
                aria-label="Appearance options"
                aria-expanded={themeMenu}
                onClick={() => setThemeMenu(!themeMenu)}
              >
                <Icon name="down" size={12} />
              </button>
              {themeMenu && (
                <div className="appearance-menu">
                  {(["system", "light", "dark"] as Appearance[]).map((a) => (
                    <button
                      key={a}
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
            <select
              aria-label="Quality for next paste"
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
              onClick={() => void readText().then(intake).catch(report)}
            >
              <Icon name="paste" size={15} />
              Paste Link
            </button>
          </div>
        </header>
        {!!tools?.missing.length && (
          <section className="tool-setup" aria-label="Download tools">
            <b>{installing ? "Installing download tools…" : "Download tools needed"}</b>
            <p>{tools.brew
              ? <><code>brew install {tools.missing.join(" ")}</code></>
              : "Install Homebrew, then check again to set up the download tools."}</p>
            <button className="primary" disabled={installing} onClick={() => tools.brew
              ? void installTools()
              : call("homebrew_website")}>
              {tools.brew ? "Install with Homebrew" : "Get Homebrew"}
            </button>
            <button disabled={installing} onClick={() => void refreshTools().catch(report)}>Check again</button>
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
          {view === "Completed" && (
            <input
              className="search"
              type="search"
              placeholder="Search completed downloads"
              aria-label="Search completed downloads"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
          )}
          {groups.every((g) => !g.jobs.length) && (
            <div className="empty">
              <div className="empty-icon">
                <Icon name={view === "Downloads" ? "tray" : "done"} size={34} />
              </div>
              <h2>
                {view === "Downloads"
                  ? "Paste a YouTube link"
                  : query
                    ? "No matches"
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
        <OutputPanel />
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
        </Sheet>
      )}
      {lists[0] && tools?.missing.length === 0 && !prefs && (
        <PlaylistSheet
          key={lists[0].id}
          id={lists[0].id}
          initial={lists[0].quality}
          onClose={() => setLists((p) => p.slice(1))}
          onDownload={(videos, quality) =>
            invoke("enqueue", { videos, quality })
          }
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
  const sample = useRef({ bytes: j.bytes, time: Date.now(), speed: 0 });
  const [speed, setSpeed] = useState(0);
  useEffect(() => {
    const s = sample.current,
      now = Date.now(),
      elapsed = now - s.time;
    if (!down || j.bytes < s.bytes) {
      sample.current = { bytes: j.bytes, time: now, speed: 0 };
      setSpeed(0);
    } else if (elapsed > 600) {
      const rate = ((j.bytes - s.bytes) * 1000) / elapsed;
      sample.current = { bytes: j.bytes, time: now, speed: rate };
      setSpeed(rate);
    }
  }, [j.bytes, down]);
  const percent = j.total
    ? Math.min(100, Math.floor((100 * j.bytes) / j.total))
    : null;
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
        {down && <progress max="100" value={percent ?? undefined} />}
        {!complete && (
          <span className={error ? "status failed" : "status"}>
            {error ||
              (down
                ? [
                    percent === null ? byteSize(j.bytes) : percent + "%",
                    speed > 0 ? byteSize(speed) + "/s" : "",
                    speed > 0 && j.total > j.bytes
                      ? Math.ceil((j.total - j.bytes) / speed) + "s left"
                      : "",
                  ]
                    .filter(Boolean)
                    .join(" · ")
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
      {j.stage === "Failed" && (
        <button
          className="icon"
          title="Remove from queue"
          aria-label={`Remove ${j.title} from queue`}
          onClick={() => call("remove_failed", { id: j.id })}
        >
          <Icon name="trash" />
        </button>
      )}
    </article>
  );
}

createRoot(document.getElementById("root")!).render(<App />);
