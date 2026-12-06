use crate::{
    queue::{Result, message},
    tools,
};
use serde_json::Value;
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    os::unix::{
        fs::{MetadataExt, symlink},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::Duration,
};

#[derive(Default, Debug, serde::Serialize)]
pub struct CombineResult {
    pub converted: usize,
    pub bitrate_kbps: Option<u32>,
}

pub struct Source {
    pub path: PathBuf,
    pub inode: Option<u64>,
    pub video: String,
}

// File-backed pipes let us wait for FFmpeg or FFprobe without filling a pipe,
// and stop the process promptly if the user confirms quitting the application.
fn execute(mut cmd: Command, stopping: &impl Fn() -> bool) -> Result<Vec<u8>> {
    let mut stdout = tempfile::tempfile().map_err(message)?;
    let mut stderr = tempfile::tempfile().map_err(message)?;
    let mut child = cmd
        .process_group(0)
        .stdout(stdout.try_clone().map_err(message)?)
        .stderr(stderr.try_clone().map_err(message)?)
        .stdin(Stdio::null())
        .spawn()
        .map_err(message)?;
    let status = loop {
        if stopping() {
            // yt-dlp may also have spawned a downloader or JavaScript runtime.
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGKILL);
            }
            let _ = child.wait();
            return Err("Export interrupted".into());
        }
        if let Some(status) = child.try_wait().map_err(message)? {
            break status;
        }
        thread::sleep(Duration::from_millis(100));
    };
    let error_length = stderr.metadata().map_err(message)?.len();
    if !status.success() || error_length != 0 {
        let mut bytes = Vec::new();
        stderr
            .seek(SeekFrom::Start(error_length.saturating_sub(8192)))
            .map_err(message)?;
        stderr.read_to_end(&mut bytes).map_err(message)?;
        return Err(tools::last_error(&bytes));
    }
    let mut bytes = Vec::new();
    stdout.rewind().map_err(message)?;
    stdout.read_to_end(&mut bytes).map_err(message)?;
    Ok(bytes)
}

fn probe(path: &Path, stopping: &impl Fn() -> bool) -> Result<(Vec<Value>, f64)> {
    let mut cmd = tools::command("ffprobe")?;
    // Video compatibility compares stream metadata; bitrate is only needed for MP3 joins.
    let bitrate = if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mp3"))
    {
        "bit_rate,"
    } else {
        ""
    };
    cmd.args(["-v", "error", "-protocol_whitelist", "file", "-show_data_hash", "sha256",
        "-show_entries", &format!("stream={bitrate}codec_type,codec_name,profile,level,width,height,pix_fmt,sample_aspect_ratio,color_space,color_range,color_transfer,color_primaries,time_base,sample_rate,channels,channel_layout,extradata_hash:stream_side_data=rotation:format=duration"),
        "-of", "json"]).arg(path);
    let mut data: Value = serde_json::from_slice(&execute(cmd, stopping)?).map_err(message)?;
    let duration = data["format"]["duration"]
        .as_str()
        .and_then(|n| n.parse::<f64>().ok())
        .filter(|d| d.is_finite() && *d > 0.0)
        .ok_or("Missing or invalid media duration")?;
    let streams = data["streams"].as_array_mut().ok_or("No media streams")?;

    Ok((std::mem::take(streams), duration))
}

fn field(v: &Value) -> String {
    match v {
        Value::Null => "unspecified".into(),
        Value::String(s) => s.clone(),
        _ => v.to_string(),
    }
}

fn difference(a: &Value, b: &Value, skip_time: bool) -> Option<String> {
    // A stream-copy remux can rewrite the MP4 clock. Decoder configuration,
    // color, rotation and audio layout still need to agree.
    for (key, label) in [
        ("codec_type", "track type"),
        ("codec_name", "codec"),
        ("width", "width"),
        ("height", "height"),
        ("pix_fmt", "pixel format"),
        ("sample_rate", "sample rate"),
        ("channels", "channel count"),
        ("channel_layout", "channel layout"),
        ("profile", "profile"),
        ("level", "level"),
        ("color_range", "color range"),
        ("color_space", "color space"),
        ("color_transfer", "transfer function"),
        ("color_primaries", "color primaries"),
        ("sample_aspect_ratio", "pixel aspect ratio"),
        ("side_data_list", "display metadata"),
        ("time_base", "time base"),
        ("extradata_hash", "decoder configuration"),
    ] {
        if a[key] == b[key] || (skip_time && key == "time_base") {
            continue;
        }
        if key == "extradata_hash" {
            return Some(format!(
                "{} decoder configuration differs",
                field(&a["codec_name"])
            ));
        }
        return Some(format!("{label} {} vs {}", field(&a[key]), field(&b[key])));
    }
    None
}

// Only pair tracks automatically when each file contains one video and one audio track.
fn av(streams: &[Value]) -> Option<(&Value, &Value)> {
    if streams.len() != 2 {
        return None;
    }
    Some((
        streams.iter().find(|s| s["codec_type"] == "video")?,
        streams.iter().find(|s| s["codec_type"] == "audio")?,
    ))
}

fn format_selector(video: &Value) -> Result<String> {
    let prefixes: &[&str] = match video["codec_name"].as_str() {
        Some("vp9") => &["vp9", "vp09"],
        Some("av1") => &["av01", "av1"],
        Some("h264") => &["avc1", "avc3", "h264"],
        _ => return Err("No YouTube rendition selector for this video codec.".into()),
    };
    let w = video["width"].as_u64().ok_or("Missing video width")?;
    let h = video["height"].as_u64().ok_or("Missing video height")?;
    Ok(prefixes
        .iter()
        .map(|p| format!("bv[vcodec^={p}][width={w}][height={h}]"))
        .collect::<Vec<_>>()
        .join("/"))
}

fn fetch_video(
    source: &Source,
    target: &Value,
    path: &Path,
    stop: &impl Fn() -> bool,
) -> Result<()> {
    if !crate::queue::valid_video(&source.video) {
        return Err("Missing original YouTube video ID.".into());
    }
    let mut cmd = crate::ytdlp::base()?;
    cmd.current_dir(path.parent().unwrap())
        .args([
            "--quiet",
            "--no-warnings",
            "--no-progress",
            "--no-playlist",
            "--match-filters",
            "!is_live",
            "-f",
            &format_selector(target)?,
            "-o",
        ])
        .arg(path.file_name().unwrap())
        .arg("--")
        .arg(format!("https://www.youtube.com/watch?v={}", source.video));
    execute(cmd, stop)?;
    Ok(())
}

struct Clip<'a> {
    source: &'a Source,
    streams: Vec<Value>,
    duration: f64,
}

fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn check_tracks(reference: &[Value], other: &[Value]) -> Result<()> {
    if reference.len() != other.len() {
        return Err(format!(
            "track count {} vs {}",
            reference.len(),
            other.len()
        ));
    }
    for (a, b) in reference.iter().zip(other) {
        if let Some(diff) = difference(a, b, false) {
            return Err(format!("{} track: {diff}", field(&a["codec_type"])));
        }
    }
    Ok(())
}

// Called only for two-track files. Map every track in reference order and
// rescale the video timestamps before passing the clip to the concat demuxer.
fn prepare_av(
    clip: &Clip,
    reference: &[Value],
    alias: &Path,
    replacement: Option<&Path>,
    stop: &impl Fn() -> bool,
) -> Result<()> {
    let (target, _) = av(reference).unwrap();
    let scale = target["time_base"]
        .as_str()
        .and_then(|s| s.strip_prefix("1/"))
        .and_then(|s| s.parse::<i32>().ok())
        .filter(|n| *n > 0)
        .ok_or("Unsupported MP4 video time base")?;
    let mut cmd = tools::command("ffmpeg")?;
    cmd.args([
        "-nostdin",
        "-v",
        "error",
        "-protocol_whitelist",
        "file",
        "-i",
    ])
    .arg(&clip.source.path);
    if let Some(path) = replacement {
        let (streams, duration) = probe(path, stop)?;
        if streams.len() != 1
            || streams[0]["codec_name"] != target["codec_name"]
            || streams[0]["width"] != target["width"]
            || streams[0]["height"] != target["height"]
        {
            return Err("YouTube returned a different video format than requested.".into());
        }
        if (duration - clip.duration).abs() > 0.15 {
            return Err(
                "The YouTube rendition has a different duration from the original download.".into(),
            );
        }
        cmd.args(["-protocol_whitelist", "file", "-i"]).arg(path);
    }
    for stream in reference {
        let map = if stream["codec_type"] == "audio" {
            "0:a:0"
        } else if replacement.is_some() {
            "1:v:0"
        } else {
            "0:v:0"
        };
        cmd.args(["-map", map]);
    }
    cmd.args([
        "-c",
        "copy",
        "-video_track_timescale",
        &scale.to_string(),
        "-map_chapters",
        "-1",
        "-f",
        "mp4",
    ])
    .arg(alias);
    execute(cmd, stop)?;
    let (prepared, duration) = probe(alias, stop)?;
    check_tracks(reference, &prepared)?;
    if (duration - clip.duration).abs() > 0.15 {
        return Err("Prepared clip duration differs from the original.".into());
    }
    Ok(())
}

pub fn export(
    sources: &[Source],
    destination: &Path,
    fetch_matching: bool,
    stopping: impl Fn() -> bool,
) -> Result<CombineResult> {
    export_with(
        sources,
        destination,
        fetch_matching,
        &stopping,
        |source, target, path| fetch_video(source, target, path, &stopping),
    )
}

fn export_with(
    sources: &[Source],
    destination: &Path,
    fetch_matching: bool,
    stopping: &impl Fn() -> bool,
    fetch: impl Fn(&Source, &Value, &Path) -> Result<()>,
) -> Result<CombineResult> {
    if sources.len() < 2 {
        return Err("Select at least two completed files.".into());
    }
    let is_mp3 = |s: &Source| {
        s.path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("mp3"))
    };
    let audio = is_mp3(&sources[0]);
    if sources.iter().any(|s| is_mp3(s) != audio) {
        return Err("Select only MP3 files or only videos for a single export.".into());
    }
    let ext = if audio { "mp3" } else { "mp4" };
    if !destination.is_absolute()
        || !destination
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(ext))
    {
        return Err(format!("Choose a .{ext} output filename."));
    }
    let collision = "That output name is already in use. Choose a new filename.";
    if destination.try_exists().map_err(message)? {
        return Err(collision.into());
    }
    let dir = tempfile::tempdir().map_err(message)?;
    let mut clips = Vec::new();
    for source in sources {
        let path = &source.path;
        let metadata = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if !metadata.is_file() || source.inode.is_some_and(|i| i != metadata.ino()) {
            return Err(format!(
                "The original file has moved or changed: {}",
                path.display()
            ));
        }
        let (streams, duration) =
            probe(path, stopping).map_err(|e| format!("{}: {e}", name(path)))?;
        clips.push(Clip {
            source,
            streams,
            duration,
        });
    }
    let (tracks, result) = if audio {
        (1, prepare_mp3s(&clips, dir.path(), stopping)?)
    } else {
        (
            prepare_videos(&clips, dir.path(), fetch_matching, stopping, fetch)?,
            CombineResult::default(),
        )
    };
    let mut manifest = String::from("ffconcat version 1.0\n");
    for i in 0..clips.len() {
        manifest.push_str(&format!("file clip-{i}.{ext}\n"));
    }
    let duration: f64 = clips.iter().map(|clip| clip.duration).sum();
    fs::write(dir.path().join("inputs.ffconcat"), manifest).map_err(message)?;
    // Stage output on the chosen volume so publishing can rename it atomically.
    let temp = tempfile::Builder::new()
        .prefix(".tubedrawer-combine-")
        .tempfile_in(destination.parent().ok_or("Missing output folder")?)
        .map_err(message)?;
    let mut cmd = tools::command("ffmpeg")?;
    cmd.current_dir(dir.path()).args([
        "-nostdin",
        "-v",
        "error",
        "-abort_on",
        "empty_output_stream",
        "-y",
        "-protocol_whitelist",
        "file",
        "-f",
        "concat",
        "-safe",
        "1",
        "-i",
        "inputs.ffconcat",
        "-map",
        "0",
        "-c",
        "copy",
        "-map_chapters",
        "-1",
    ]);
    if audio {
        // Xing/LAME gapless durations omit padding that is still present in the
        // copied packets. Use those packets' durations for the joined timeline.
        cmd.args([
            "-bsf:a",
            "setts=ts='if(N,PREV_OUTDTS+max(1,PREV_OUTDURATION),0)'",
        ]);
    }
    cmd.args(["-f", ext]).arg(temp.path());
    execute(cmd, stopping)?;
    let (streams, actual_duration) = probe(temp.path(), stopping)?;
    if streams.len() != tracks
        || (audio && streams[0]["codec_name"] != "mp3")
        || (actual_duration - duration).abs() > 0.15 + sources.len() as f64 * 0.06
    {
        return Err("FFmpeg output did not match the selected tracks and duration.".into());
    }
    if stopping() {
        return Err("Export interrupted".into());
    }
    temp.persist_noclobber(destination)
        .map(|_| result)
        .map_err(|e| {
            if e.error.kind() == std::io::ErrorKind::AlreadyExists {
                collision.into()
            } else {
                message(e)
            }
        })
}

fn prepare_videos(
    clips: &[Clip],
    dir: &Path,
    fetch_matching: bool,
    stopping: &impl Fn() -> bool,
    fetch: impl Fn(&Source, &Value, &Path) -> Result<()>,
) -> Result<usize> {
    for clip in clips {
        if !clip.streams.iter().any(|s| s["codec_type"] == "video") {
            return Err(format!(
                "{} contains no video track.",
                name(&clip.source.path)
            ));
        }
    }
    // Favor the existing codec shared by the most clips. Ties follow playback order.
    let mut reference_index = 0;
    if clips.iter().all(|c| av(&c.streams).is_some()) {
        let mut counts = std::collections::HashMap::new();
        let codecs: Vec<_> = clips
            .iter()
            .map(|c| {
                av(&c.streams).unwrap().0["codec_name"]
                    .as_str()
                    .unwrap_or("")
            })
            .collect();
        for codec in &codecs {
            *counts.entry(*codec).or_insert(0usize) += 1;
        }
        let most = *counts.values().max().unwrap();
        reference_index = codecs.iter().position(|c| counts[c] == most).unwrap();
    }
    let reference = &clips[reference_index];
    let expected = &reference.streams;
    for (index, clip) in clips.iter().enumerate() {
        let alias = format!("clip-{index}.mp4");
        let path = dir.join(&alias);
        let describe = |error: String| {
            format!(
                "{} and {}: {error}",
                name(&reference.source.path),
                name(&clip.source.path)
            )
        };
        if expected == &clip.streams {
            symlink(&clip.source.path, &path).map_err(message)?;
        } else if let (Some((v, a)), Some((other, audio))) = (av(expected), av(&clip.streams)) {
            if let Some(diff) = difference(a, audio, false) {
                return Err(describe(format!("audio {diff}")));
            }
            let replacement = if v["codec_name"] != other["codec_name"] {
                let mismatch = format!(
                    "video codec {} vs {}",
                    field(&v["codec_name"]),
                    field(&other["codec_name"])
                );
                if v["width"] != other["width"] || v["height"] != other["height"] {
                    return Err(describe(format!(
                        "{mismatch}; dimensions {}×{} vs {}×{}",
                        v["width"], v["height"], other["width"], other["height"]
                    )));
                }
                if !fetch_matching {
                    return Err(describe(format!(
                        "{mismatch}. Enable “Fetch matching video tracks” to try a same-resolution rendition."
                    )));
                }
                let file = dir.join(format!("video-{index}.media"));
                fetch(clip.source, v, &file).map_err(|e| {
                    format!(
                        "Could not fetch matching {} video for {}: {e}",
                        field(&v["codec_name"]),
                        name(&clip.source.path)
                    )
                })?;
                Some(file)
            } else {
                if let Some(diff) = difference(v, other, true) {
                    return Err(describe(format!("video {diff}")));
                }
                None
            };
            prepare_av(clip, expected, &path, replacement.as_deref(), stopping)
                .map_err(describe)?;
        } else {
            check_tracks(expected, &clip.streams).map_err(describe)?;
            symlink(&clip.source.path, &path).map_err(message)?;
        }
    }
    Ok(expected.len())
}

// LAME's available constant bitrates depend on the MPEG sample-rate family.
// For a VBR source ffprobe reports an average; pick the nearest legal bitrate.
// Among equally good rates prefer the layout that copies the most tracks.
fn mp3_conversion_target(formats: &[(u32, u64)], highest_bps: u32) -> ((u32, u64), u32) {
    const MPEG1: &[u32] = &[
        32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ];
    const MPEG2: &[u32] = &[8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    let channels = formats.iter().map(|f| f.1).max().unwrap();
    let highest_rate = formats.iter().map(|f| f.0).max().unwrap();
    [
        8000u32, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000,
    ]
    .into_iter()
    .map(|rate| {
        let bitrates = match rate {
            8000..=12000 => &MPEG2[..8], // MPEG-2.5 encoder maximum is 64 kb/s
            16000..=24000 => MPEG2,
            _ => MPEG1,
        };
        let kbps = *bitrates
            .iter()
            .min_by_key(|&&k| (k * 1000).abs_diff(highest_bps))
            .unwrap();
        ((rate, channels), kbps)
    })
    .min_by_key(|(format, kbps)| {
        let copies = formats.iter().filter(|&f| f == format).count();
        (
            (kbps * 1000).abs_diff(highest_bps),
            std::cmp::Reverse(copies),
            format.0.abs_diff(highest_rate),
        )
    })
    .unwrap()
}

fn prepare_mp3s(clips: &[Clip], dir: &Path, stopping: &impl Fn() -> bool) -> Result<CombineResult> {
    let mut formats = Vec::with_capacity(clips.len());
    for clip in clips {
        let mut audio = clip.streams.iter().filter(|s| s["codec_type"] == "audio");
        let format = audio.next().and_then(|s| {
            if s["codec_name"] != "mp3" {
                return None;
            }
            let rate = s["sample_rate"].as_str()?.parse::<u32>().ok()?;
            let channels = s["channels"].as_u64()?;
            (rate > 0 && (1..=2).contains(&channels)).then_some((rate, channels))
        });
        if audio.next().is_some() || format.is_none() {
            return Err(format!(
                "{} must contain one mono or stereo MP3 track.",
                name(&clip.source.path)
            ));
        }
        formats.push(format.unwrap());
    }
    let mut target = formats[0];
    let mut result = CombineResult::default();
    let mut encoder_rate = String::new();
    if formats.iter().any(|&f| f != target) {
        let mut highest_bps = 0;
        for clip in clips {
            let bps = clip
                .streams
                .iter()
                .find(|s| s["codec_type"] == "audio")
                .and_then(|s| s["bit_rate"].as_str())
                .and_then(|s| s.parse::<u32>().ok())
                .filter(|&v| v > 0)
                .ok_or_else(|| {
                    format!(
                        "Cannot determine the MP3 bitrate of {}.",
                        name(&clip.source.path)
                    )
                })?;
            highest_bps = highest_bps.max(bps);
        }
        let (format, kbps) = mp3_conversion_target(&formats, highest_bps);
        target = format;
        result.bitrate_kbps = Some(kbps);
        encoder_rate = format!("{kbps}k");
    }
    for (i, (clip, format)) in clips.iter().zip(formats).enumerate() {
        let path = dir.join(format!("clip-{i}.mp3"));
        if format == target && clip.streams.len() == 1 {
            symlink(&clip.source.path, path).map_err(message)?;
            continue;
        }
        let mut cmd = tools::command("ffmpeg")?;
        cmd.args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-i",
        ])
        .arg(&clip.source.path)
        .args(["-map", "0:a:0", "-map_metadata", "-1"]);
        if format == target {
            cmd.args(["-c:a", "copy"]);
        } else {
            cmd.args([
                "-c:a",
                "libmp3lame",
                "-b:a",
                &encoder_rate,
                "-ar",
                &target.0.to_string(),
                "-ac",
                &target.1.to_string(),
            ]);
            result.converted += 1;
        }
        cmd.arg(&path);
        execute(cmd, stopping).map_err(|e| format!("{}: {e}", name(&clip.source.path)))?;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn ffmpeg(args: &[&str], path: &Path) {
        let out = tools::command("ffmpeg")
            .unwrap()
            .args(["-v", "error"])
            .args(args)
            .arg(path)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn hashes(path: &Path, stream: &str) -> Vec<u8> {
        let out = tools::command("ffprobe")
            .unwrap()
            .args([
                "-v",
                "error",
                "-select_streams",
                stream,
                "-show_packets",
                "-show_data_hash",
                "sha256",
                "-show_entries",
                "packet=data_hash",
                "-of",
                "csv=p=0",
            ])
            .arg(path)
            .output()
            .unwrap();
        assert!(out.status.success());
        // Ignore packet side data, which carries container-specific trim metadata.
        String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .flat_map(|line| line.split(','))
            .filter(|v| v.starts_with("SHA256:"))
            .flat_map(|v| v.bytes())
            .collect()
    }

    #[test]
    #[ignore = "requires FFmpeg with VP9 and Opus encoders"]
    fn combines_alternate_video_with_original_audio_in_playback_order() {
        let root = tempfile::tempdir().unwrap();
        let colors = ["red", "green", "blue"];
        let encoders = tools::command("ffmpeg")
            .unwrap()
            .arg("-encoders")
            .output()
            .unwrap();
        let encoders = String::from_utf8_lossy(&encoders.stdout);
        let first = if encoders.contains("libaom-av1") {
            "libaom-av1"
        } else {
            "mpeg4"
        };
        let clips: Vec<_> = colors
            .iter()
            .enumerate()
            .map(|(i, color)| {
                let path = root.path().join(format!("movement-{i}.mp4"));
                ffmpeg(
                    &[
                        "-f",
                        "lavfi",
                        "-i",
                        &format!("color={color}:s=96x96:r=25"),
                        "-f",
                        "lavfi",
                        "-i",
                        &format!("sine=frequency={}:sample_rate=48000", 220 * (i + 1)),
                        "-t",
                        "0.6",
                        "-ac",
                        "2",
                        "-c:a",
                        "libopus",
                        "-c:v",
                        if i == 0 { first } else { "libvpx-vp9" },
                        "-threads",
                        "1",
                        "-video_track_timescale",
                        if i == 1 { "16000" } else { "12800" },
                    ],
                    &path,
                );
                Source {
                    path,
                    inode: None,
                    video: format!("aaaaaaaaaa{i}"),
                }
            })
            .collect();
        let alt = root.path().join("movement-0.webm");
        ffmpeg(
            &[
                "-f",
                "lavfi",
                "-i",
                "color=red:s=96x96:r=25",
                "-t",
                "0.6",
                "-c:v",
                "libvpx-vp9",
                "-threads",
                "1",
            ],
            &alt,
        );
        let out = root.path().join("sonata.mp4");
        let called = Cell::new(0);
        let fetch = |source: &Source, target: &Value, to: &Path| {
            called.set(called.get() + 1);
            assert_eq!(source.video, clips[0].video);
            assert!(format_selector(target)?.contains("bv[vcodec^=vp9][width=96][height=96]"));
            fs::copy(&alt, to).map_err(message)?;
            Ok(())
        };
        let error = export_with(&clips, &out, false, &|| false, &fetch).unwrap_err();
        assert!(error.contains("video codec vp9 vs"));
        assert_eq!(called.get(), 0);
        let unavailable = export_with(&clips, &out, true, &|| false, |_, _, _| {
            Err("Requested format is not available".into())
        })
        .unwrap_err();
        assert!(unavailable.contains("movement-0.mp4"));
        assert!(!out.exists());

        export_with(&clips, &out, true, &|| false, fetch).unwrap();
        assert_eq!(called.get(), 1);
        for (track, first_path) in [("a", &clips[0].path), ("v", &alt)] {
            let mut expected = hashes(first_path, track);
            assert!(!expected.is_empty());
            for clip in &clips[1..] {
                expected.extend(hashes(&clip.path, track));
            }
            assert_eq!(hashes(&out, track), expected);
        }
    }
}
