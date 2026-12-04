# TubeDrawer project plan

TubeDrawer is a free, YouTube-only desktop app for Apple Silicon Macs built with Tauri, React, TypeScript, and Rust. Paste a link, see which video is downloading, and open the finished file in Finder. The default destination is **`~/Downloads` itself**. A different folder can be chosen in Settings.

**Platform target.** Develop and test on Apple Silicon. Build the Tauri app and its bundled worker/runtime for `aarch64-apple-darwin` and distribute one native arm64 DMG.

**Release acceptance test.** On a clean Apple Silicon Mac, paste five distinct public YouTube video links in one operation. With the default **Highest available** quality, all five enter the queue and produce playable files directly in Downloads. The fifth download follows the same path as the first. A failure affects its own row and can be retried independently. TubeDrawer imposes no download quota, cooldown, or premium tier.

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

**Design target.** Use this mockup as the visual reference for implementation reviews. Its working title becomes **TubeDrawer**, and its example folder becomes **Downloads**, and its quality label becomes **Highest available**. Preserve the compact two-pane layout, system typography, slim progress bars, understated row dividers, and blue primary action. The video thumbnails supply most of the color. Put infrequent controls in Settings, a sheet, or the row menu so pasting a link remains a single obvious action.

- **Main window.** Follow the approved mockup with a tinted sidebar, Downloads and Completed views, Settings, a preset menu, and a prominent Paste Link button. Downloads groups active jobs above today’s completions. Completed is searchable across all history. A footer opens the current destination.
- **Input.** Cmd-V, Paste Link, and dropping a URL use the same intake handler. Accept newline-separated links, regular watch links, Shorts, and youtu.be links. Preserve paste order. Classify the URL before extracting a video ID. For single videos, normalize IDs so alternate URLs for an already-active video with the same settings focus its row. Show invalid entries individually while valid neighbors continue. Leave normal paste behavior intact in text fields.
- **Detect the link automatically.** A video link starts a single-video job. A playlist URL, or a watch/short link containing a playlist ID, opens the playlist sheet automatically. For a mixed watch/playlist link, mark the current video in the list so it is easy to find.
- **Expand and select.** Fetch every page of the playlist in source order. Show each entry with a checkbox, title, and duration when available. Initially check every downloadable entry and show known unavailable entries disabled with a reason. Provide **Select all**, **Deselect all**, and **Download N videos**. Preserve checkbox edits as later pages arrive. Deselect all also applies to entries that arrive later. Enable Download once enumeration is complete and at least one entry is checked. If loading stops early, offer to retry the missing page. Closing the sheet queues nothing.
- **One quality choice per download.** Each new link or playlist starts at **Highest available**. A manual toolbar choice applies to the current paste or drop, and the next intake starts at the default again. The playlist sheet has one quality selector for the entire batch. On confirmation, copy the selected policy and destination to every checked entry in a single enqueue operation. Preserve that choice through retries.
- **Rows.** Show thumbnail, title, channel, actual resolution/container, and the current stage. Show speed and ETA when measurable. Unknown totals get an indeterminate indicator and a byte count. Double-click opens the finished file. A separate button reveals it in Finder. Missing or moved files get a clear row status.
- **Appearance.** Start in **System** and follow macOS Light or Dark immediately, including changes while the window is open. Place a small appearance button in the toolbar, to the left of the preset, so **Paste Link** remains the primary action. Clicking the button toggles directly to the opposite of the displayed appearance and saves that explicit **Light** or **Dark** choice. A small attached menu offers **System**, **Light**, and **Dark**, with the current preference checked. Choosing System immediately reapplies the current macOS appearance and resumes tracking.
- **Theme and accessibility.** Store the three-state preference across launches. In System mode, derive the effective colors from the current OS appearance. Apply the effective theme consistently to the window chrome, sidebar, rows, settings, and playlist sheets. Give the toolbar button a keyboard-accessible action and a label describing the next action, such as “Switch to dark mode.” Check contrast for secondary text, progress, selection, and focus rings in both themes. Use text labels for failures and keep controls reachable at reduced window widths.

### Settings

The sidebar gear, **TubeDrawer → Settings…**, and **⌘,** open the same compact preferences window. Put two controls in the first release.

| Preference | Default | Behavior |
| --- | --- | --- |
| Download folder | `~/Downloads` | Show the current path and a **Choose Folder…** button. A confirmed change applies to newly queued jobs. Canceling the picker preserves the previous folder. |
| Simultaneous downloads | 2 | A segmented control offers **1**, **2**, or **3**. Apply the new limit to the scheduler immediately. When lowering it, allow active jobs to finish. |

Save each change immediately and restore it on relaunch. Appearance stays one click away in the toolbar, including the option to follow the system. Quality stays beside **Paste Link** and in the playlist sheet because the choice applies to the current download or batch.

## Codebase and ownership

Use one repository with a conventional Tauri/Vite layout. The directory names below describe the planned scaffold.

| Path | Owns |
| --- | --- |
| `src/` | React views for downloads, history, playlist selection, and settings. A small Tauri client sends commands, subscribes to updates, and reloads a snapshot on window reopen. |
| `src-tauri/src/` | Rust commands, SQLite migrations and queue store, scheduler, worker supervision, destination allocation, final file publication, and macOS open/reveal actions. |
| `engine/src/` | TypeScript modules for YouTube inspection, deterministic format selection, streaming transfers, MP4/WebM output, and a command-line entry point for the bundled worker. |
| `tests/fixtures/` | Sanitized format catalogs, small redistributable media samples, and scripted worker messages shared by integration tests. |
| `src-tauri/binaries/` | Build output for the worker and runtime for the Apple Silicon target. Pin dependencies and reproduce this output during packaging. |

**Process boundary.** React invokes commands such as `enqueue_links`, `select_formats`, `cancel_job`, `retry_job`, and `reveal_file`. Rust is the sole writer of job state and starts a worker for each active job. Rust admits waiting jobs in submission order as capacity becomes available. Bundle the JavaScript runtime with the app. The end user needs only the app. [Tauri sidecar packaging](https://v2.tauri.app/learn/sidecar-nodejs/)

**Worker protocol.** Use versioned newline-delimited JSON on stdin/stdout and diagnostic text on stderr. Commands identify the job, attempt, and operation. Responses report metadata, format choices, stage, byte counters, staged artifact, or a typed failure. Validate messages at the Rust boundary and ignore stale attempts. Media bytes flow directly to disk. Rust sends small updates to React over a Tauri channel. Emit progress at roughly four updates per second per job and send stage changes immediately. [Tauri channels](https://v2.tauri.app/develop/calling-frontend/)

## Toolchain and dependency versions

At scaffolding and during dependency upgrades, select the **newest stable releases that work together** on the Apple Silicon macOS target. Apply this to Rust, TypeScript, Tauri’s Rust crates, CLI, JavaScript API and plugins, and all other packages, including React, Vite, the worker runtime, YouTube.js, Mediabunny, and development/test tooling. Resolve versions from the official stable release channel or package registry at implementation time. Check the current major release as well as updates within existing manifest ranges. [Rust releases](https://github.com/rust-lang/rust/releases) · [Tauri releases](https://github.com/tauri-apps/tauri/releases) · [TypeScript releases](https://github.com/microsoft/TypeScript/releases)

- **Pin a working build.** Record the exact Rust version in `rust-toolchain.toml`, pin the JavaScript runtime and package manager, and commit the JavaScript workspace lockfile and `Cargo.lock`. Use frozen JavaScript installs and Cargo’s `--locked` option in CI and release builds.
- **Verify compatibility.** Check peer dependencies, minimum Rust and runtime versions, Tauri crate/plugin/API compatibility, and the macOS deployment target. Validate the chosen set with TypeScript type-checks, Rust checks and tests, and a packaged Mac build. For changes to the worker runtime, YouTube adapter, or media writer, exercise the packaged download and playback path.
- **Explain exceptions.** When the newest stable version breaks a supported build or download path, use the newest compatible release and record the affected package, failing version, symptom, and condition for retrying the upgrade. Update transitive dependencies within their parents’ supported ranges.

## The download engine

1. **Inspect.** Isolate `youtubei.js` in one adapter that accepts a video or playlist ID. Return metadata and tracks the worker can actually read, including codec, container, resolution, frame rate, audio language, and size when known. Resolve fresh stream access at transfer time. YouTube.js uses an internal YouTube API. Discovering a title or listing a format is insufficient evidence that its bytes can be retrieved. Record observed delivery modes and actionable failures in the first milestone. [YouTube.js](https://ytjs.dev/) · [Download options](https://ytjs.dev/api/youtubei.js/namespaces/Types/interfaces/DownloadOptions)
2. **Select.** Snapshot the preset and destination at enqueue time. **Highest available** has no resolution cap. For each video, choose the highest native resolution the engine can retrieve and write with audio, comparing frame rate next and bitrate within equivalent encodings. Pair separate tracks when that gives better quality. At equal quality, prefer a combined stream. An optional resolution cap, such as **Up to 1080p**, selects the best available source at or below it for every checked video. For a playlist containing 2160p and 720p originals, Highest available yields 2160p and 720p respectively. Up to 1080p yields 1080p and 720p if those tracks exist. Keep the source resolution and show the actual result per row. If a video has no supported match, give that row an actionable error and let the rest proceed.
3. **Transfer.** Stream each selected track into a job-specific temporary directory on the destination volume. Apply backpressure and cancellation throughout. Compute totals across both tracks only when both sizes are known. Capture track identity, length, and validators where available so interrupted transfers can be checked on retry.
4. **Assemble.** A compatible combined stream needs validation only. For separate tracks, use Mediabunny’s encoded packet APIs to write a container, preserving timestamps, track offsets, and codec configuration. Keep reads and writes bounded for multi-gigabyte files. Begin with H.264/AAC MP4. Extend **Highest available** to all tested codec/container combinations and **Audio only** for supported source audio. State the actual output type in the UI. First-release presets use source codecs without transcoding. [Mediabunny packet sources](https://mediabunny.dev/guide/media-sources) · [File output](https://mediabunny.dev/guide/writing-media-files)
5. **Validate and publish.** Reopen the staged file and inspect its tracks, duration, and readable samples near the beginning and end. Rust sanitizes the title, picks a collision-safe name, and publishes on the destination volume with atomic no-overwrite semantics. If another process wins the name, allocate a suffix and retry. Complete the job after successful publication. An unrelated existing file must always survive.

## Queue, persistence, and failures

**Settings → Simultaneous downloads** defaults to **2**. Offer 1, 2, or 3 and remember the choice across launches. Two lets a second video progress while bounding overlapping highest-quality transfers, temporary files, and merge work. Three is an opt-in throughput choice. This is an app resource budget. YouTube may still request a longer delay at any setting.

Count one slot per active video across all pastes and confirmed playlists. The scheduler reserves the slot before starting its worker and holds it through transfer, merge, validation, and publication. Separate audio and video tracks share the same slot. A queued entry, a playlist awaiting selection, or a job waiting to retry consumes no download slot. Load playlist metadata a page at a time and defer per-video format inspection until admission. Release the slot when work stops, including after cancellation or a worker crash. On a server-requested rate-limit delay, defer new YouTube requests until the delay expires.

Raising the limit admits waiting jobs immediately. Lowering it lets current jobs finish and admits another only once the active count falls below the new limit.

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
| 1. Prove the engine | Minimal Tauri shell and packaged TypeScript worker. Test a controlled public upload with separate video and audio, plus a combined stream when available. | A clean Apple Silicon Mac runs the packaged app, downloads real media end to end, and opens the assembled MP4 in QuickTime. Check duration, seek near the end, and verify audio sync. Record Mac model, macOS version, dependency versions, available formats, and results. If stream access fails, investigate the adapter before investing in the rest of the UI. |
| 2. Build the queue | Rust scheduler, SQLite, worker protocol, cancellation, and collision-safe publication. | Queue five videos from a mix of individual links and a playlist. At the default, observe at most two active jobs. Change 2 → 3 → 1 mid-transfer and verify admission, uninterrupted running jobs, and persistence after relaunch. Simulate a canceled or crashed worker and verify that a queued video gets its slot. A failed item can be retried independently. Cancel during transfer and merging, quit mid-job, and simulate a crash on either side of the final move. Recover exactly one final file per successful job. |
| 3. Deliver the approved window | Implement paste/drop, presets, progress rows, history, folder selection, and Finder actions. | The real five-link flow works by keyboard. On first launch all output goes directly to Downloads. A changed destination applies to subsequent jobs. Compare a screenshot of the populated Downloads window against the design reference at the same window size. Check sidebar and toolbar placement, row density, progress, and Finder actions. On a fresh install, check System mode under both macOS appearances. Change macOS appearance with the window open, toggle once to override it, relaunch to verify persistence, then choose System and verify live tracking resumes. Check keyboard focus and selection in each theme. |
| 4. Add playlists and output choices | Playlist inspection and selection, manual format sheet, validated best-quality and audio-only paths. | Paste a multi-page playlist and a watch link carrying its ID. Both expand to the same complete ordered checklist. Verify the initial checked count, unavailable rows, select/deselect all, selection during pagination, and the disabled empty-selection action. Selecting two out of five queues exactly those two. Test mixed-resolution sources under Highest available and under a shared 1080p cap. A fresh single-video paste starts at Highest available even after a manual playlist override. Every offered output has a corresponding tested stream and writer path. |
| 5. Package and verify | Self-contained macOS release build, pinned worker/runtime, and release smoke test. | The distributed build passes the five-link test without developer tools installed. Check that the packaged app and bundled worker/runtime run natively as arm64. For public DMG distribution, sign and notarize the app and embedded executable, then test first launch on a clean Apple Silicon Mac. |

**Regression strategy.** Make format choice, URL parsing, scheduler transitions, stale events, filename collisions, and startup recovery deterministic tests. Use local media fixtures for muxing and a controlled HTTP fixture for range support, early disconnect, changed content, and absent length. Use live public uploads as a separate release check. This distinguishes a change at YouTube from a regression in the local queue or media writer.

**First implementation task.** Package the smallest worker that can inspect one public video, retrieve its actual streams, assemble a compatible MP4, and return a verified output path to Rust. Keep the adapter independently testable so a future YouTube change can be diagnosed from the worker before opening the UI.
