# TubeDrawer

A minimalist YouTube downloader for Apple Silicon Macs. The first development build has a React/TypeScript window, a Rust queue backed by SQLite, and a native Rust video download worker.

Successful [Apple Silicon builds](https://github.com/pcaocn/tubedrawer/actions/workflows/macos.yml) include a downloadable **TubeDrawer-arm64** development artifact. The app bundles its media worker. These development builds are not notarized.

## Run on a Mac

Install the Xcode Command Line Tools, Rust via rustup, and the Node version in `.nvmrc`. From the repository root:

```sh
npm ci
npm run dev
```

The development command builds the arm64 worker and opens the Tauri window. To build the local macOS application and DMG, run `npm run build`. Build output is under `src-tauri/target/aarch64-apple-darwin/release/bundle/`. The app bundles the Rust worker and a TypeScript helper for playlist listing.

## Using the app

Paste or drop a YouTube URL. A video joins the queue immediately. A playlist, including a watch link with a playlist ID, opens a checklist. All available entries start selected. Choose a quality once for the batch. The next paste starts at **Highest available**.

The default destination is `~/Downloads`. The sidebar gear and **⌘,** open folder and concurrency settings. The default is two simultaneous downloads. The toolbar appearance control toggles Light and Dark and has a **System** option. Closing the window keeps the queue running. Completed rows offer double-click to open and a Finder button to reveal the file.

## Verification

```sh
npm test
npm run prepare:release
cargo test --locked --manifest-path native/Cargo.toml
cargo test --locked --manifest-path src-tauri/Cargo.toml
```

Tests cover URL classification, source-quality selection, muxing real video/audio fixtures, active job limits, persistence, and collision-safe finalization. The two short media fixtures were generated from a test pattern and sine wave. On an Apple Silicon Mac, exercise the standalone worker with:

```sh
src-tauri/binaries/tubedrawer-worker-aarch64-apple-darwin --self-test tests/fixtures
```

Run `npm run check:download -- "YOUTUBE_VIDEO_URL"` after building the app for a live check of the same Apple Silicon binary the queue launches. Add `--compare` to run a separately installed yt-dlp on the same video and network. This development command checks the output files for audio and video packets, prints each result, and removes its temporary files. The app and its build do not use yt-dlp or Python.

To retain a live output or inspect individual events, create an empty working directory and run the worker with `download VIDEO_ID best DIRECTORY`. It reports stages as JSON lines and writes the validated result there. The desktop app handles staging cleanup and final filenames.

## Current scope

The Rust worker reads the video’s public watch-page player response, selects a direct stream or an advertised HLS rendition, and falls back to the offered SABR stream when neither supplies a usable pair. For on-demand HLS it resolves audio groups, initialization segments, and byte ranges. Supported streams are packet-copied to MP4. Rust handles fragmented MP4, ordinary MP4 and WebM inputs. Rust also remuxes H.264/HEVC and AAC MPEG transport streams. A bundled TypeScript helper lists playlist entries. Each selected video goes through the Rust worker.

A successful reference run of yt-dlp on an Apple Silicon Mac downloaded video `9CizY2XBcno` as 859 HLS video fragments plus a separate audio stream. The native worker still needs a successful live download of that video. The watch-page request on the development network redirects to Google’s verification page before format discovery. On the test Mac the watch page instead advertised SABR. The Rust worker can request on-demand SABR media, read UMP responses, and continue from received segments. Server-side verification and player-script-dependent URLs may still prevent a live transfer. The short local media tests exercise transfer and MP4 assembly independently of YouTube.

Interrupted jobs can be retried from the beginning. Byte-range resume, scheduled retry/backoff, incremental playlist presentation, and audio-only export are follow-up work in [PLAN.md](PLAN.md).
