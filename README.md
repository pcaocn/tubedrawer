# TubeDrawer

A minimalist YouTube downloader for Apple Silicon Macs. The first development build has a React/TypeScript window, a Rust queue backed by SQLite, and a self-contained TypeScript media worker.

Successful [Apple Silicon builds](https://github.com/pcaocn/tubedrawer/actions/workflows/macos.yml) include a downloadable **TubeDrawer-arm64** development artifact. The app bundles its media worker. These development builds are not notarized.

## Run on a Mac

Install the Xcode Command Line Tools, Rust via rustup, and the Node version in `.nvmrc`. From the repository root:

```sh
npm ci
npm run dev
```

The development command builds the arm64 worker and opens the Tauri window. To build the local macOS application and DMG, run `npm run build`. Build output is under `src-tauri/target/aarch64-apple-darwin/release/bundle/`. The worker includes its runtime. Downloading and merging use TypeScript libraries.

## Using the app

Paste or drop a YouTube URL. A video joins the queue immediately. A playlist, including a watch link with a playlist ID, opens a checklist. All available entries start selected. Choose a quality once for the batch. The next paste starts at **Highest available**.

The default destination is `~/Downloads`. The sidebar gear and **⌘,** open folder and concurrency settings. The default is two simultaneous downloads. The toolbar appearance control toggles Light and Dark and has a **System** option. Closing the window keeps the queue running. Completed rows offer double-click to open and a Finder button to reveal the file.

## Verification

```sh
npm test
npm run prepare:release
cargo test --locked --manifest-path src-tauri/Cargo.toml
```

Tests cover URL classification, source-quality selection, muxing real video/audio fixtures, active job limits, persistence, and collision-safe finalization. The two short media fixtures were generated from a test pattern and sine wave. On an Apple Silicon Mac, exercise the standalone worker with:

```sh
src-tauri/binaries/tubedrawer-worker-aarch64-apple-darwin --self-test tests/fixtures
```

Run `npm run check:download -- "YOUTUBE_VIDEO_URL"` for a live check of the production worker source. Add `--compare` to run a separately installed yt-dlp on the same video and network. This development command checks the output files for audio and video packets, prints each result, and removes its temporary files. The app and its build do not use yt-dlp or Python.

To retain a live output or inspect individual events, create an empty working directory and run the worker with `download VIDEO_ID best DIRECTORY`. It reports stages as JSON lines and writes the validated result there. The desktop app handles staging cleanup and final filenames.

## Current scope

This first build supports public, on-demand video, combined or separate tracks, playlists, and manual retry. MP4 or WebM is selected from the available tracks. The worker supports direct streams, SABR, and on-demand HLS playlists advertised by the web player. For HLS it selects a rendition within the chosen quality limit and muxes its packets with playlist audio or a separately advertised audio track. Manifest discovery still depends on what YouTube returns to the current session. Some sources or networks may deny media delivery. A live probe during development resolved titles and formats but received HTTP 403 from the media host. Successful media-file verification used local fixtures.

When YouTube rejects verification, TubeDrawer ends the transfer on the first rejection and offers **Open on YouTube**. The original watch page opens in your default browser. Other failed downloads retain their Retry action.

Interrupted jobs can be retried from the beginning. Byte-range resume, scheduled retry/backoff, incremental playlist presentation, and audio-only export are follow-up work in [PLAN.md](PLAN.md).
