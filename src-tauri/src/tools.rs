use crate::queue::{Result, message};
use serde::Serialize;
use std::{
    env,
    ffi::OsString,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::Mutex,
};

fn directories() -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from("/opt/homebrew/bin")];
    dirs.extend(
        env::split_paths(&env::var_os("PATH").unwrap_or_default()).filter(|p| p.is_absolute()),
    );
    dirs
}
fn find(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    dirs.iter().map(|dir| dir.join(name)).find(|p| {
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}
pub fn command(name: &str) -> Result<Command> {
    command_in(&directories(), name)
}
fn command_in(dirs: &[PathBuf], name: &str) -> Result<Command> {
    let path = find(dirs, name).ok_or_else(|| {
        format!("{name} is missing. Open TubeDrawer Settings to install the download tools.")
    })?;
    let path_env: OsString = env::join_paths(dirs).map_err(message)?;
    let mut command = Command::new(path);
    command.env("PATH", path_env).stdin(Stdio::null());
    Ok(command)
}
#[derive(Serialize)]
pub struct ToolStatus {
    pub brew: bool,
    pub missing: Vec<&'static str>,
}
pub fn status() -> ToolStatus {
    status_in(&directories())
}
fn status_in(dirs: &[PathBuf]) -> ToolStatus {
    let mut missing = Vec::new();
    if find(dirs, "yt-dlp").is_none() {
        missing.push("yt-dlp");
    }
    if find(dirs, "ffmpeg").is_none() || find(dirs, "ffprobe").is_none() {
        missing.push("ffmpeg");
    }
    if find(dirs, "deno").is_none() && !missing.contains(&"yt-dlp") {
        missing.push("deno");
    }
    ToolStatus {
        brew: find(dirs, "brew").is_some(),
        missing,
    }
}
static INSTALL: Mutex<()> = Mutex::new(());
pub fn install(ffmpeg_only: bool) -> Result<ToolStatus> {
    let _lock = INSTALL
        .try_lock()
        .map_err(|_| "Installation is already running".to_owned())?;
    install_in(&directories(), ffmpeg_only)
}
fn install_in(dirs: &[PathBuf], ffmpeg_only: bool) -> Result<ToolStatus> {
    let mut tools = status_in(dirs);
    if ffmpeg_only { tools.missing.retain(|name| *name == "ffmpeg"); }
    if !tools.missing.is_empty() {
        let output = command_in(dirs, "brew")?
            .arg("install")
            .args(&tools.missing)
            .env("NONINTERACTIVE", "1")
            .output()
            .map_err(message)?;
        if !output.status.success() {
            return Err(format!(
                "Homebrew installation failed. {}",
                last_error(&output.stderr)
            ));
        }
    }
    Ok(status_in(dirs))
}
pub fn last_error(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let lines = text.lines().filter(|s| !s.trim().is_empty());
    let line = lines
        .clone()
        .filter(|s| s.starts_with("ERROR:") || s.starts_with("Error:"))
        .last()
        .or_else(|| lines.last())
        .unwrap_or("Process exited without an error message.");
    line.split_whitespace()
        .map(|word| if word.contains("://") { "[URL]" } else { word })
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(500)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn checks_are_read_only_and_install_runs_only_missing_formulae() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = [dir.path().to_path_buf()];
        let exe = |name: &str, content: &str| {
            let file = dir.path().join(name);
            fs::write(&file, content).unwrap();
            fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
        };
        assert!(!status_in(&dirs).brew);
        assert_eq!(status_in(&dirs).missing, ["yt-dlp", "ffmpeg"]);
        exe(
            "brew",
            r#"#!/bin/sh
dir=${0%/*}
echo "$@" >> "$dir/calls"
for name in "$@"; do
  case "$name" in
    yt-dlp) names="yt-dlp deno" ;;
    ffmpeg) names="ffmpeg ffprobe" ;;
    *) continue ;;
  esac
  for tool in $names; do : > "$dir/$tool"; /bin/chmod +x "$dir/$tool"; done
done
"#,
        );
        let after_startup = install_in(&dirs, true).unwrap();
        assert_eq!(after_startup.missing, ["yt-dlp"]);
        assert_eq!(fs::read_to_string(dir.path().join("calls")).unwrap(), "install ffmpeg\n");
        for name in ["calls", "ffmpeg", "ffprobe"] {
            fs::remove_file(dir.path().join(name)).unwrap();
        }
        exe("yt-dlp", "");
        exe("deno", "");
        assert_eq!(status_in(&dirs).missing, ["ffmpeg"]);
        assert!(!dir.path().join("calls").exists());
        assert!(install_in(&dirs, true).unwrap().missing.is_empty());
        assert!(install_in(&dirs, true).unwrap().missing.is_empty());
        assert_eq!(
            fs::read_to_string(dir.path().join("calls")).unwrap(),
            "install ffmpeg\n"
        );
    }
}
