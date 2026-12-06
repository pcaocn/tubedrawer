use crate::{
    queue::{Result, message, valid_quality, valid_video},
    tools,
};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Command, Stdio},
    thread,
};

fn emit(value: Value) {
    println!("{value}");
}
fn base() -> Result<Command> {
    let mut cmd = tools::command("yt-dlp")?;
    cmd.env("PYTHONUNBUFFERED", "1").args([
        "--ignore-config",
        "--no-color",
        "--no-quiet",
        "--output-na-placeholder",
        "null",
    ]);
    Ok(cmd)
}
fn playlist(id: &str) -> Result<()> {
    if !(2..=128).contains(&id.len())
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
    {
        return Err("Invalid playlist ID".into());
    }
    let mut cmd = base()?;
    cmd.args([
        "--yes-playlist",
        "--flat-playlist",
        "--dump-single-json",
        "--",
    ])
    .arg(format!("https://www.youtube.com/playlist?list={id}"));
    let mut data = None;
    read_output(&mut cmd, |line| {
        if line.starts_with('{') {
            data = Some(serde_json::from_str::<Value>(line).map_err(message)?);
        } else {
            log(line);
        }
        Ok(())
    })?;
    let p = data.ok_or("yt-dlp returned no playlist information")?;
    let entries = p["entries"]
        .as_array()
        .ok_or("yt-dlp returned no playlist entries")?
        .iter()
        .map(|e| {
            let id = e["id"].as_str().unwrap_or("");
            let title = e["title"].as_str().unwrap_or("Unavailable");
            let available = valid_video(id)
                && !matches!(
                    e["availability"].as_str(),
                    Some("private" | "needs_auth" | "premium_only" | "subscriber_only")
                )
                && !matches!(title, "[Private video]" | "[Deleted video]" | "Unavailable");
            let duration = e["duration"]
                .as_f64()
                .map(|d| {
                    let s = d as u64;
                    if s >= 3600 {
                        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
                    } else {
                        format!("{}:{:02}", s / 60, s % 60)
                    }
                })
                .unwrap_or_default();
            json!({"id":id,"title":title,"duration":duration,"available":available})
        })
        .collect::<Vec<_>>();
    emit(
        json!({"kind":"playlist","title":p["title"].as_str().unwrap_or("Playlist"),"entries":entries}),
    );
    Ok(())
}
fn selector(quality: &str) -> String {
    if quality == "best" {
        return "bv*+ba/b".into();
    }
    // Landscape and portrait sources use the shorter dimension for the quality label.
    format!(
        "bv*[height<={quality}]+ba/bv*[width<={quality}]+ba/b[height<={quality}]/b[width<={quality}]"
    )
}
fn configure(cmd: &mut Command, quality: &str, dir: &Path) {
    let metadata = r#"before_dl:TD {"event":"metadata","title":%(title)j,"author":%(channel,uploader)j,"width":%(width)j,"height":%(height)j,"duration":%(duration)j}"#;
    let progress = r#"download:TD {"event":"progress","video":%(info.vcodec)j,"audio":%(info.acodec)j,"status":%(progress.status)j,"total":%(progress.total_bytes)j,"estimate":%(progress.total_bytes_estimate)j,"bytes":%(progress.downloaded_bytes)j,"display":%(progress._default_template)j}"#;
    cmd.current_dir(dir)
        .args([
            "--no-simulate",
            "--no-playlist",
            "--newline",
            "--progress",
            "--progress-delta",
            "0.4",
        ])
        .args([
            "--match-filters",
            "!is_live",
            "--merge-output-format",
            "mp4",
            "--remux-video",
            "mp4",
        ])
        .args(["-o", "result.%(ext)s", "-f", &selector(quality)])
        .args(["--print", metadata, "--progress-template", progress])
        .args(["--print", r#"post_process:TD {"event":"merge"}"#])
        .args([
            "--print",
            r#"after_move:TD {"event":"saved","ext":%(ext)j}"#,
        ]);
}
fn validate(file: &Path, expected: Option<f64>) -> Result<()> {
    let result = tools::command("ffprobe")?
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type:format=duration,format_name",
            "-of",
            "json",
        ])
        .arg(file)
        .output()
        .map_err(message)?;
    if !result.status.success() {
        return Err(format!(
            "Cannot read downloaded MP4. {}",
            tools::last_error(&result.stderr)
        ));
    }
    let info: Value = serde_json::from_slice(&result.stdout).map_err(message)?;
    let streams = info["streams"].as_array().ok_or("Missing MP4 tracks")?;
    let len = info["format"]["duration"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.);
    if !["video", "audio"]
        .iter()
        .all(|k| streams.iter().any(|s| s["codec_type"] == *k))
        || !info["format"]["format_name"]
            .as_str()
            .unwrap_or("")
            .split(',')
            .any(|v| v == "mp4")
        || !len.is_finite()
        || len <= 0.
    {
        return Err("yt-dlp output is missing a playable audio or video track.".into());
    }
    if expected.is_some_and(|s| (s - len).abs() > 2f64.max(s * 0.01)) {
        return Err("MP4 duration differs from the source.".into());
    }
    Ok(())
}
fn log(line: &str) {
    if !line.trim().is_empty() {
        emit(json!({"kind":"log", "text":line}));
    }
}

fn read_output(cmd: &mut Command, mut stdout: impl FnMut(&str) -> Result<()>) -> Result<()> {
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(message)?;
    let stderr = child.stderr.take().unwrap();
    // Drain both pipes so ffmpeg warnings cannot stall a running transfer.
    let errors = thread::spawn(move || {
        let mut reason = String::new();
        for line in BufReader::new(stderr).lines().map_while(|r| r.ok()) {
            log(&line);
            if line.starts_with("ERROR:") || !reason.starts_with("ERROR:") {
                reason = tools::last_error(line.as_bytes());
            }
        }
        reason
    });
    let read = BufReader::new(child.stdout.take().unwrap())
        .lines()
        .try_for_each(|line| stdout(&line.map_err(message)?));
    if read.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(message)?;
    let reason = errors.join().unwrap_or_default();
    read?;
    if !status.success() {
        return Err(if reason.is_empty() {
            format!("yt-dlp exited with {status}")
        } else {
            reason
        });
    }
    Ok(())
}

// yt-dlp reports transfer bytes separately for each selected format. Its live HLS
// estimate can change as fragments arrive. Keep numerator and denominator on the same track.
fn track_progress(event: &Value) -> Option<Value> {
    let bytes = event["bytes"].as_u64()?;
    let total = ["total", "estimate"].into_iter()
        .filter_map(|field| event[field].as_u64())
        .find(|size| *size > 0).unwrap_or(0);
    let track = if event["video"] == "none" {
        "Audio"
    } else if event["audio"] == "none" {
        "Video"
    } else {
        "Media"
    };
    Some(json!({"kind":"progress","bytes":bytes,"total":total,"track":track,"finished":event["status"] == "finished"}))
}

fn capture(cmd: &mut Command, dir: &Path) -> Result<()> {
    let mut duration = None;
    let mut saved = false;
    read_output(cmd, |line| {
        let Some(data) = line.strip_prefix("TD ") else {
            log(line);
            return Ok(());
        };
        let e: Value = serde_json::from_str(data).map_err(message)?;
        match e["event"].as_str() {
            Some("metadata") => {
                duration = e["duration"].as_f64();
                let resolution = e["height"]
                    .as_u64()
                    .unwrap_or(0)
                    .min(e["width"].as_u64().unwrap_or(u64::MAX));
                emit(
                    json!({"kind":"metadata","author":e["author"].as_str().unwrap_or(""),"title":e["title"].as_str().unwrap_or("YouTube video"),"resolution":resolution,"extension":"mp4","total":0}),
                );
            }
            Some("progress") => {
                if let Some(display) = e["display"].as_str() {
                    log(&format!("[download] {display}"));
                }
                if let Some(update) = track_progress(&e) {
                    emit(update);
                }
            }
            Some("merge") => emit(json!({"kind":"stage","stage":"Merging"})),
            Some("saved") => saved = e["ext"] == "mp4",
            _ => (),
        }
        Ok(())
    })?;
    if !saved {
        return Err("yt-dlp did not produce an on-demand MP4.".into());
    }
    let path = dir.join("result.mp4");
    emit(json!({"kind":"stage","stage":"Validating"}));
    validate(&path, duration)?;
    let bytes = path.metadata().map_err(message)?.len();
    emit(json!({"kind":"progress","bytes":bytes,"total":bytes}));
    emit(json!({"kind":"ready","extension":"mp4"}));
    Ok(())
}
pub fn run(args: &[String]) -> Result<()> {
    match args {
        [cmd, id] if cmd == "playlist" => playlist(id),
        [cmd, id, quality, dir]
            if cmd == "download" && valid_video(id) && valid_quality(quality) =>
        {
            let missing = tools::status().missing;
            if !missing.is_empty() {
                return Err(format!(
                    "Missing {}. Install the download tools in Settings.",
                    missing.join(", ")
                ));
            }
            let dir = Path::new(dir).canonicalize().map_err(message)?;
            let mut cmd = base()?;
            configure(&mut cmd, quality, &dir);
            cmd.arg("--")
                .arg(format!("https://www.youtube.com/watch?v={id}"));
            capture(&mut cmd, &dir)
        }
        _ => Err("Invalid download worker arguments".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fragment_estimates_and_audio_bytes_belong_to_the_current_track() {
        let video = track_progress(&json!({"bytes":100, "estimate":1000, "audio":"none", "status":"downloading"})).unwrap();
        assert_eq!(video, json!({"kind":"progress","bytes":100,"total":1000,"track":"Video","finished":false}));
        let audio = track_progress(&json!({"bytes":10, "total":200, "estimate":120, "video":"none"})).unwrap();
        assert_eq!(audio["total"], 200);
        assert_eq!(audio["bytes"], 10);
        assert_eq!(audio["track"], "Audio");
        assert_eq!(track_progress(&json!({"bytes":30})).unwrap()["total"], 0);
        assert_eq!(track_progress(&json!({"bytes":30,"status":"finished"})).unwrap()["finished"], true);
    }

    #[test]
    #[ignore = "requires yt-dlp, ffmpeg and ffprobe"]
    fn installed_yt_dlp_merges_separate_tracks() {
        let dir = tempfile::tempdir().unwrap();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/fixtures")
            .canonicalize()
            .unwrap();
        let video = fixtures.join("video.mp4");
        let audio = fixtures.join("audio.m4a");
        let info = json!({
            "id":"fixturetest","title":"Test \"clip\"","duration":3,"extractor":"generic","extractor_key":"Generic","webpage_url":"https://example.invalid/fixture",
            "formats":[
                {"format_id":"137","ext":"mp4","width":160,"height":90,"vcodec":"avc1","acodec":"none","url":format!("file://{}",video.display())},
                {"format_id":"140","ext":"m4a","acodec":"mp4a.40.2","vcodec":"none","url":format!("file://{}",audio.display())}
            ]
        });
        let info_path = dir.path().join("source.info.json");
        std::fs::write(&info_path, serde_json::to_vec(&info).unwrap()).unwrap();
        let mut cmd = base().unwrap();
        configure(&mut cmd, "1080", dir.path());
        cmd.arg("--enable-file-urls")
            .arg("--load-info-json")
            .arg(info_path);
        capture(&mut cmd, dir.path()).unwrap();
        for (track, input) in [("v:0", video), ("a:0", audio)] {
            let digest = |path: &Path| {
                let out = tools::command("ffmpeg")
                    .unwrap()
                    .args(["-v", "error", "-i"])
                    .arg(path)
                    .args([
                        "-map",
                        &format!("0:{track}"),
                        "-c",
                        "copy",
                        "-f",
                        "hash",
                        "-hash",
                        "sha256",
                        "-",
                    ])
                    .output()
                    .unwrap();
                assert!(out.status.success());
                out.stdout
            };
            assert_eq!(digest(&input), digest(&dir.path().join("result.mp4")));
        }
    }
}
