# TubeDrawer

TubeDrawer is a YouTube downloader for Apple Silicon Macs. The Tauri app manages the queue and files. Homebrew supplies yt-dlp for video and playlist discovery, Deno for YouTube player support, and FFmpeg for merging the original streams into MP4.

## Use on a Mac

Download **TubeDrawer-arm64** from a successful [Apple Silicon build](https://github.com/pcaocn/tubedrawer/actions/workflows/macos.yml). Extract the ZIP and open TubeDrawer. Development builds are unsigned or ad-hoc signed and are not notarized.

TubeDrawer looks for executable tools in the Apple Silicon Homebrew location and on its process PATH. On launch, if FFmpeg or FFprobe is missing and Homebrew is available, TubeDrawer runs `brew install ffmpeg`. For other missing tools or a failed installation, the app offers **Install with Homebrew**. If Homebrew itself is missing, **Get Homebrew** opens the official installation site. Return to the app and click **Check again** after installing. To update the downloader independently, run `brew upgrade yt-dlp`.

Choose **MP4 video** (default) or **MP3 audio** beside **Paste Link**, then paste or drop a YouTube link. A playlist opens a checklist. All available videos start selected. A single video enters the queue immediately. MP3 mode downloads the best audio-only stream. FFmpeg encodes it to MP3 at a target of 320 kb/s when conversion is needed. The format applies to every selected playlist entry. Downloads save to `~/Downloads`. Settings controls the destination and the number of simultaneous jobs, initially two. Appearance follows macOS. Click the sun or moon to choose System, Light, or Dark.

In MP4 mode the app downloads on-demand video and audio and requests MP4 stream copying. The source codecs determine playback compatibility. A job completes after FFprobe confirms audio, video and duration and the app publishes the file. Each row shows the selected resolution and the current track’s transfer progress. Finished downloads move to Completed. TubeDrawer checks saved paths every five seconds and clears history entries for moved, deleted, or replaced videos. It keeps history while the destination folder is unavailable. Removing a history entry keeps the saved file. Failed jobs show the downloader error and offer Retry and Remove. Turn on **Settings → Enable Terminal**, then expand Terminal at the bottom of the window to see live yt-dlp progress, warnings, and errors tagged by video or playlist ID. Copy output copies the latest 500 lines from this app session.

Closing the window or pressing ⌘Q quits TubeDrawer. During an active download, choose Keep Downloading or Quit. Interrupted jobs can be retried on relaunch.

For a Downloads access prompt, allow TubeDrawer under **System Settings → Privacy & Security → Files & Folders → TubeDrawer → Downloads Folder**. On the same volume, intermediate tracks are stored in TubeDrawer’s Application Support folder. The app publishes the finished video to the chosen destination.

## Combine finished videos

In **Completed**, choose **Combine videos…**. Check clips in playback order, use the arrows to reorder them, then choose **Save combined MP4…** and a new filename. The export copies the encoded streams directly. For clips with one video and one audio track, TubeDrawer can align MP4 video time bases and track order. If the video codecs differ, enable **Fetch matching video tracks from YouTube if needed**. TubeDrawer requests a temporary video-only rendition at the same dimensions, favoring the codec used by the most selected clips. It keeps the original audio and checks the replacement’s duration and stream settings before joining. Export requires compatible streams and an available matching rendition for each replacement. The original downloads stay in history and on disk. The combined MP4 is a separate file at the location you choose.

## Combine finished MP3s

In **Completed**, choose **Combine MP3s…** (or **Combine files… → MP3 audio**). Select the tracks in playback order, then choose **Save combined MP3…**. Tracks with matching sample rates and channel counts are joined directly, including tracks with different bitrates. When conversion is needed, TubeDrawer retains stereo if present and selects a compatible sample rate that keeps as many tracks as possible. Only tracks needing conversion are encoded at the highest bitrate among the selected files. For variable-bitrate files, TubeDrawer uses the reported average and chooses the closest supported MP3 encoding rate. The result is saved to a new file.

## Build

Install Xcode Command Line Tools, Rust via rustup, and the Node version listed in `.nvmrc`. From the project root run:

```sh
npm ci
npm run dev
```

Build and open the Apple Silicon app from the project root:

```sh
npm run build && open src-tauri/target/aarch64-apple-darwin/release/bundle/macos/TubeDrawer.app
```

DMG packaging is optional. To request a distribution image, run `npm run build -- --bundles dmg`. The app launches the user's yt-dlp executable. Homebrew manages its Python runtime and dependencies.

## Verify

```sh
npm test
npm run build:ui
cargo test --locked --manifest-path src-tauri/Cargo.toml
cargo test --locked --manifest-path src-tauri/Cargo.toml installed_yt_dlp_merges_separate_tracks -- --ignored
```

The last test requires yt-dlp and FFmpeg. It downloads two local fixture tracks through yt-dlp, builds an MP4, and compares the encoded stream hashes. To exercise the production worker directly on a Mac, use an empty staging directory:

```sh
out=$(mktemp -d "$HOME/Downloads/TubeDrawer-test.XXXXXX")
cargo run --quiet --locked --manifest-path src-tauri/Cargo.toml -- --worker download 9CizY2XBcno "$out"
```

The worker emits JSON events and writes `result.mp4` after a successful transfer. The desktop queue handles staging cleanup and assigns the final title-based filename.
