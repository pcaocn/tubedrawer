# TubeDrawer project plan

TubeDrawer is a free, YouTube-only macOS desktop app built with Tauri, React, TypeScript, and Rust. Paste a link, see which video is downloading, and open the finished file in Finder. The default destination is **`~/Downloads` itself**. A different folder can be chosen in Settings.

**Release acceptance test.** On a clean Mac, paste five distinct public YouTube video links in one operation. With the saved preset, all five enter the queue and produce playable files directly in Downloads. The fifth download follows the same path as the first. A failure affects its own row and can be retried independently. TubeDrawer imposes no download quota, cooldown, or premium tier.

## What we learned from the reference apps

| Evidence in the reference project | TubeDrawer decision |
| --- | --- |
| Arroxy’s Quick Download and format screens expose an active profile and the formats a particular source actually offers. [Screens and profiles](https://github.com/Arroxy/Arroxy/blob/6df64a067f063c53a25c8deaca02e1345ffb1f87/README.md#features) | Keep the current preset beside **Paste Link**. Resolve each source and display the actual output resolution. Put detailed choices in a sheet. |
| Arroxy keeps the latest progress sample per job and discards pending samples when a stage changes. Its retry service tracks attempts and checks that a job is still eligible when a timer fires. [Progress handling](https://github.com/Arroxy/Arroxy/blob/6df64a067f063c53a25c8deaca02e1345ffb1f87/src/main/services/download/QueueProgressCoalescer.ts) · [Retry handling](https://github.com/Arroxy/Arroxy/blob/6df64a067f063c53a25c8deaca02e1345ffb1f87/src/main/services/download/QueueAutoRetry.ts) | Coalesce byte updates, deliver stage changes immediately, and let Rust alone decide whether a job may restart. A late progress event or timer must never revive a canceled job. |
| Open Video Downloader uses Vue and Tauri/Rust, delegates downloads to yt-dlp, and handles progress, stage changes, and completion separately in the frontend. [Architecture](https://github.com/jely2002/youtube-dl-gui/blob/c402ee39c0eabab68934c48f8b787ff37a1577b0/README.md#how-it-works) · [Progress listeners](https://github.com/jely2002/youtube-dl-gui/blob/c402ee39c0eabab68934c48f8b787ff37a1577b0/src/tauri/listeners/progress.ts) | Use a narrow typed boundary between React and Rust. Give the media worker its own protocol so changes to YouTube delivery stay localized. |
| Open Video Downloader’s end-to-end tests select entries from a two-item playlist and inspect the resulting queue cards. [Playlist tests](https://github.com/jely2002/youtube-dl-gui/blob/c402ee39c0eabab68934c48f8b787ff37a1577b0/tests/e2e/playlist-selection.spec.ts) | Test the IDs and number of jobs created. With only item 2 selected, the queue must contain exactly item 2. |

The reference applications demonstrate queue and interaction patterns. TubeDrawer’s download engine is an independent implementation in TypeScript, with Rust supervising it. Live YouTube compatibility is the first open engineering question.

## The Mac experience

![Approved light-mode Downloads window with a tinted sidebar, a preset beside Paste Link, and thumbnail rows grouped by download status](docs/design/downloads-window.jpg)

**Design target.** Use this mockup as the visual reference for implementation reviews. Its working title becomes **TubeDrawer**, and its example folder becomes **Downloads** on first launch. Preserve the compact two-pane layout, system typography, slim progress bars, understated row dividers, and blue primary action. The video thumbnails supply most of the color. Put infrequent controls in Settings, a sheet, or the row menu so pasting a link remains a single obvious action.

- **Main window.** Follow the approved mockup with a tinted sidebar, Downloads and Completed views, Settings, a preset menu, and a prominent Paste Link button. Downloads groups active jobs above today’s completions. Completed is searchable across all history. A footer opens the current destination.
- **Input.** Cmd-V, Paste Link, and dropping a URL use the same intake handler. Accept newline-separated links, regular watch links, Shorts, and youtu.be links. Preserve paste order. Normalize video IDs so alternate URLs for an already-active video with the same settings focus its row. Show invalid entries individually while valid neighbors continue. Leave normal paste behavior intact in text fields.
- **Playlist intent.** A watch link with a playlist parameter defaults to the current video and offers **Select from playlist…**. A playlist URL opens a checklist with titles, durations, and a **Download N videos** button. Each selected entry becomes an ordinary video job. Entry-level failures remain visible.
- **Rows.** Show thumbnail, title, channel, actual resolution/container, and the current stage. Show speed and ETA when measurable. Unknown totals get an indeterminate indicator and a byte count. Double-click opens the finished file. A separate button reveals it in Finder. Missing or moved files get a clear row status.
- **Appearance.** Support system light/dark appearance, visible keyboard focus and selection, accessible control names, and text labels for failures. Keep controls reachable by keyboard and at reduced window widths.

## Codebase and ownership

Use one repository with a conventional Tauri/Vite layout. The directory names below describe the planned scaffold.

| Path | Owns |
| --- | --- |
| `src/` | React views for downloads, history, playlist selection, and settings. A small Tauri client sends commands, subscribes to updates, and reloads a snapshot on window reopen. |
| `src-tauri/src/` | Rust commands, SQLite migrations and queue store, scheduler, worker supervision, destination allocation, final file publication, and macOS open/reveal actions. |
| `engine/src/` | TypeScript modules for YouTube inspection, deterministic format selection, streaming transfers, MP4/WebM output, and a command-line entry point for the bundled worker. |
| `tests/fixtures/` | Sanitized format catalogs, small redistributable media samples, and scripted worker messages shared by integration tests. |
| `src-tauri/binaries/` | Build output for the worker and runtime for the target Mac architecture. Pin dependencies and reproduce this output during packaging. |

**Process boundary.** React invokes commands such as `enqueue_links`, `select_formats`, `cancel_job`, `retry_job`, and `reveal_file`. Rust is the sole writer of job state and starts a worker for each active job. Start with two active jobs and queue the rest in submission order. Bundle the JavaScript runtime with the app. The end user needs only the app. [Tauri sidecar packaging](https://v2.tauri.app/learn/sidecar-nodejs/)

**Worker protocol.** Use versioned newline-delimited JSON on stdin/stdout and diagnostic text on stderr. Commands identify the job, attempt, and operation. Responses report metadata, format choices, stage, byte counters, staged artifact, or a typed failure. Validate messages at the Rust boundary and ignore stale attempts. Media bytes flow directly to disk. Rust sends small updates to React over a Tauri channel. Emit progress at roughly four updates per second per job and send stage changes immediately. [Tauri channels](https://v2.tauri.app/develop/calling-frontend/)

## Toolchain and dependency versions

At scaffolding and during dependency upgrades, select the **newest stable releases that work together** on the supported macOS targets. Apply this to Rust, TypeScript, Tauri’s Rust crates, CLI, JavaScript API and plugins, and all other packages, including React, Vite, the worker runtime, YouTube.js, Mediabunny, and development/test tooling. Resolve versions from the official stable release channel or package registry at implementation time. Check the current major release as well as updates within existing manifest ranges. [Rust releases](https://github.com/rust-lang/rust/releases) · [Tauri releases](https://github.com/tauri-apps/tauri/releases) · [TypeScript releases](https://github.com/microsoft/TypeScript/releases)

- **Pin a working build.** Record the exact Rust version in `rust-toolchain.toml`, pin the JavaScript runtime and package manager, and commit the JavaScript workspace lockfile and `Cargo.lock`. Use frozen JavaScript installs and Cargo’s `--locked` option in CI and release builds.
- **Verify compatibility.** Check peer dependencies, minimum Rust and runtime versions, Tauri crate/plugin/API compatibility, and the macOS deployment target. Validate the chosen set with TypeScript type-checks, Rust checks and tests, and a packaged Mac build. For changes to the worker runtime, YouTube adapter, or media writer, exercise the packaged download and playback path.
- **Explain exceptions.** When the newest stable version breaks a supported build or download path, use the newest compatible release and record the affected package, failing version, symptom, and condition for retrying the upgrade. Update transitive dependencies within their parents’ supported ranges.

## The download engine

1. **Inspect.** Isolate `youtubei.js` in one adapter that accepts a video or playlist ID. Return metadata and tracks the worker can actually read, including codec, container, resolution, frame rate, audio language, and size when known. Resolve fresh stream access at transfer time. YouTube.js uses an internal YouTube API. Discovering a title or listing a format is insufficient evidence that its bytes can be retrieved. Record observed delivery modes and actionable failures in the first milestone. [YouTube.js](https://ytjs.dev/) · [Download options](https://ytjs.dev/api/youtubei.js/namespaces/Types/interfaces/DownloadOptions)
2. **Select.** Snapshot the preset and destination at enqueue time. The default **Up to 1080p MP4** selects H.264 video and AAC audio. Compare compatible combined streams and separate tracks by resolution, then frame rate. Prefer a combined stream at equivalent quality. Separate 1080p tracks should win over a combined 720p file. Display the chosen resolution. If no compatible pair exists, present available alternatives in the format sheet.
3. **Transfer.** Stream each selected track into a job-specific temporary directory on the destination volume. Apply backpressure and cancellation throughout. Compute totals across both tracks only when both sizes are known. Capture track identity, length, and validators where available so interrupted transfers can be checked on retry.
4. **Assemble.** A compatible combined stream needs validation only. For separate tracks, use Mediabunny’s encoded packet APIs to write a container, preserving timestamps, track offsets, and codec configuration. Keep reads and writes bounded for multi-gigabyte files. Begin with H.264/AAC MP4. Add **Best available** for tested codec/container combinations and **Audio only** for supported source audio. State the actual output type in the UI. First-release presets use source codecs without transcoding. [Mediabunny packet sources](https://mediabunny.dev/guide/media-sources) · [File output](https://mediabunny.dev/guide/writing-media-files)
5. **Validate and publish.** Reopen the staged file and inspect its tracks, duration, and readable samples near the beginning and end. Rust sanitizes the title, picks a collision-safe name, and publishes on the destination volume with atomic no-overwrite semantics. If another process wins the name, allocate a suffix and retry. Complete the job after successful publication. An unrelated existing file must always survive.

## Queue, persistence, and failures

Persist the source ID, original URL, preset snapshot, selected format IDs, destination, attempt, state, staged paths, and final output identity in SQLite under Application Support. Store settings there too. Keep transient stream URLs out of history. Separate persistent stage transitions from frequent display-only speed samples.

| Event | Expected behavior |
| --- | --- |
| Source inspected | Advance from reading to queued for transfer, or wait for a format/playlist choice. An unresolved choice leaves other jobs runnable. |
| Transfer finishes | Advance to merging if needed, then validating and publishing. Show completion only when the final file can be opened. |
| Network interruption or server rate limit | Retry transient failures with bounded backoff and honor a server-provided retry delay. Reinspect expired streams. Resume a partial track only after confirming identity and a matching range response. Otherwise restart that track. |
| Access unavailable or unsupported format | Explain the failure on that row. Offer a format choice when one exists. Keep every other job moving. |
| Folder unavailable, disk full, or filename conflict | Let the user choose a writable folder or free space and retry. Preserve validated work where possible. Use distinct filenames for jobs with identical titles. |
| Cancel, quit, or crash | Cancel stops the worker and cleans up its owned temporary files. Quit saves recoverable work. On relaunch, reconcile interrupted jobs with staged and published file identities. A crash after the final move must not duplicate the file or publish a second completion. |

## Implementation milestones

| Order | Deliverable | Done when |
| --- | --- | --- |
| 1. Prove the engine | Minimal Tauri shell and packaged TypeScript worker. Test a controlled public upload with separate video and audio, plus a combined stream when available. | A clean Mac runs the packaged app, downloads real media end to end, and opens the assembled MP4 in QuickTime. Check duration, seek near the end, and verify audio sync. Record Mac architecture, OS, dependency versions, available formats, and results. If stream access fails, investigate the adapter before investing in the rest of the UI. |
| 2. Build the queue | Rust scheduler, SQLite, worker protocol, cancellation, and collision-safe publication. | A five-link batch completes. A failed item can be retried independently. Cancel during transfer and merging, quit mid-job, and simulate a crash on either side of the final move. Recover exactly one final file per successful job. |
| 3. Deliver the approved window | Implement paste/drop, presets, progress rows, history, folder selection, and Finder actions. | The real five-link flow works by keyboard. On first launch all output goes directly to Downloads. A changed destination applies to subsequent jobs. Compare a screenshot of the populated Downloads window against the design reference at the same window size. Check sidebar and toolbar placement, row density, progress, and Finder actions. Verify focus and selection separately in both light and dark appearances. |
| 4. Add playlists and output choices | Playlist inspection and selection, manual format sheet, validated best-quality and audio-only paths. | Selecting two out of five creates exactly those two jobs. A watch link in a playlist downloads one video by default. Every offered output has a corresponding tested stream and writer path. |
| 5. Package and verify | Self-contained macOS release build, pinned worker/runtime, and release smoke test. | The distributed build passes the five-link test without developer tools installed. Verify on each Mac architecture advertised by the release. For public DMG distribution, sign and notarize the app and embedded executable, then test first launch on a clean Mac. |

**Regression strategy.** Make format choice, URL parsing, scheduler transitions, stale events, filename collisions, and startup recovery deterministic tests. Use local media fixtures for muxing and a controlled HTTP fixture for range support, early disconnect, changed content, and absent length. Use live public uploads as a separate release check. This distinguishes a change at YouTube from a regression in the local queue or media writer.

**First implementation task.** Package the smallest worker that can inspect one public video, retrieve its actual streams, assemble a compatible MP4, and return a verified output path to Rust. Keep the adapter independently testable so a future YouTube change can be diagnosed from the worker before opening the UI.
