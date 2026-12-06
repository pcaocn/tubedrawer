use crate::{
    queue::{Result, message},
    tools,
};
use serde_json::Value;
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    os::unix::fs::{MetadataExt, symlink},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::Duration,
};

pub struct Source {
    pub path: PathBuf,
    pub inode: Option<u64>,
}

// File-backed pipes let us wait for FFmpeg or FFprobe without filling a pipe,
// and stop the process promptly if the user confirms quitting the application.
fn execute(mut cmd: Command, stopping: &impl Fn() -> bool) -> Result<Vec<u8>> {
    let mut stdout = tempfile::tempfile().map_err(message)?;
    let mut stderr = tempfile::tempfile().map_err(message)?;
    let mut child = cmd
        .stdout(stdout.try_clone().map_err(message)?)
        .stderr(stderr.try_clone().map_err(message)?)
        .stdin(Stdio::null())
        .spawn()
        .map_err(message)?;
    let status = loop {
        if stopping() {
            let _ = child.kill();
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
    cmd.args(["-v", "error", "-protocol_whitelist", "file", "-show_data_hash", "sha256",
        "-show_entries", "stream=codec_type,codec_name,profile,level,width,height,pix_fmt,sample_aspect_ratio,color_space,color_range,color_transfer,color_primaries,time_base,sample_rate,channels,channel_layout,extradata_hash:stream_side_data=rotation:format=duration",
        "-of", "json"]).arg(path);
    let mut data: Value = serde_json::from_slice(&execute(cmd, stopping)?).map_err(message)?;
    let duration = data["format"]["duration"]
        .as_str()
        .and_then(|n| n.parse::<f64>().ok())
        .filter(|d| d.is_finite() && *d > 0.0)
        .ok_or("Missing or invalid media duration")?;
    let streams = data["streams"].as_array_mut().ok_or("No media streams")?;
    if !streams.iter().any(|s| s["codec_type"] == "video") {
        return Err("No video stream".into());
    }
    Ok((std::mem::take(streams), duration))
}

pub fn export(sources: &[Source], destination: &Path, stopping: impl Fn() -> bool) -> Result<()> {
    if sources.len() < 2 {
        return Err("Select at least two completed videos.".into());
    }
    if !destination.is_absolute()
        || !destination
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
    {
        return Err("Choose an MP4 output filename.".into());
    }
    let collision = "That output name is already in use. Choose a new filename.";
    if destination.try_exists().map_err(message)? {
        return Err(collision.into());
    }
    let dir = tempfile::tempdir().map_err(message)?;
    let mut manifest = String::from("ffconcat version 1.0\n");
    let mut expected = None;
    let mut duration = 0.0;
    for (index, source) in sources.iter().enumerate() {
        let path = &source.path;
        let metadata = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if !metadata.is_file() || source.inode.is_some_and(|i| i != metadata.ino()) {
            return Err(format!(
                "The original file has moved or changed: {}",
                path.display()
            ));
        }
        let (streams, seconds) =
            probe(path, &stopping).map_err(|e| format!("{}: {e}", path.display()))?;
        if expected.as_ref().is_some_and(|first| *first != streams) {
            return Err(format!(
                "{} has a different stream layout or encoding from the first video. Choose files with matching video and audio settings for a lossless join.",
                path.display()
            ));
        }
        expected.get_or_insert(streams);
        duration += seconds;
        // Only generated, relative names enter the concat language. Source paths
        // can contain quotes, newlines, or any other valid macOS filename bytes.
        let alias = format!("clip-{index}.mp4");
        symlink(path, dir.path().join(&alias)).map_err(message)?;
        manifest.push_str(&format!("file {alias}\n"));
    }
    fs::write(dir.path().join("inputs.ffconcat"), manifest).map_err(message)?;
    // Stage output on the chosen volume so publishing can rename it atomically.
    let temp = tempfile::Builder::new()
        .prefix(".tubedrawer-combine-")
        .tempfile_in(destination.parent().ok_or("Missing output folder")?)
        .map_err(message)?;
    let mut cmd = tools::command("ffmpeg")?;
    cmd.current_dir(dir.path())
        .args([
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
            "-f",
            "mp4",
        ])
        .arg(temp.path());
    execute(cmd, &stopping)?;
    let (streams, actual_duration) = probe(temp.path(), &stopping)?;
    if streams.len() != expected.as_ref().unwrap().len()
        || (actual_duration - duration).abs() > 0.15 + sources.len() as f64 * 0.06
    {
        return Err("FFmpeg output did not match the selected tracks and duration.".into());
    }
    if stopping() {
        return Err("Export interrupted".into());
    }
    temp.persist_noclobber(destination)
        .map(|_| ())
        .map_err(|e| {
            if e.error.kind() == std::io::ErrorKind::AlreadyExists {
                collision.into()
            } else {
                message(e)
            }
        })
}
