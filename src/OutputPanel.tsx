import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { Icon } from "./Icon";

interface OutputLine {
  sequence: number;
  source: string;
  text: string;
}

export function OutputPanel() {
  const [open, setOpen] = useState(false);
  const [lines, setLines] = useState<OutputLine[]>([]);
  const [error, setError] = useState("");
  const [copied, setCopied] = useState(false);
  const cursor = useRef(0);
  const pane = useRef<HTMLPreElement>(null);
  const follow = useRef(true);

  useEffect(() => {
    if (!open) return;
    let active = true;
    let timer: number;
    async function refresh() {
      try {
        const batch = await invoke<OutputLine[]>("terminal_output", { after: cursor.current });
        if (active && batch.length) {
          cursor.current = batch[batch.length - 1].sequence;
          setLines(previous => [...previous, ...batch].slice(-500));
        }
      } catch (e) {
        if (active) setError(String(e));
      } finally {
        if (active) timer = window.setTimeout(refresh, 500);
      }
    }
    void refresh();
    return () => { active = false; window.clearTimeout(timer); };
  }, [open]);

  useLayoutEffect(() => {
    if (pane.current && follow.current) pane.current.scrollTop = pane.current.scrollHeight;
  }, [lines, open]);

  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(false), 1600);
    return () => window.clearTimeout(timer);
  }, [copied]);

  const output = lines.map(line => `[${line.source}] ${line.text}`).join("\n");
  async function copy() {
    try {
      await writeText(output);
      setCopied(true);
      setError("");
    } catch (e) {
      setError(String(e));
    }
  }

  return (
    <section className="terminal" aria-label="Terminal">
      <div className="terminal-bar">
        <button className="plain terminal-toggle" aria-controls="terminal-lines" aria-expanded={open}
          onClick={() => { follow.current = true; setOpen(!open); }}>
          <Icon name="terminal" size={17} />
          Terminal
          <span className="terminal-source">yt-dlp output</span>
          <Icon name="down" size={13} />
        </button>
        {open && <button className="plain terminal-copy" disabled={!lines.length}
          onClick={() => void copy()}>{copied ? "Copied" : "Copy output"}</button>}
      </div>
      {error && <small role="alert">{error}</small>}
      <pre id="terminal-lines" ref={pane} hidden={!open} tabIndex={0} aria-label="Download transcript"
        onScroll={e => {
          const el = e.currentTarget;
          follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 16;
        }}>{output || "Waiting for yt-dlp…"}</pre>
    </section>
  );
}
