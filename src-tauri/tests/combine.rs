use serde_json::Value;
use std::{fs, path::Path, process::Command};
use tubedrawer::combine::{Source, export};
use tubedrawer::tools;

fn success(cmd: &mut Command) -> Vec<u8> {
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

fn clip(path: &Path, color: &str, tone: &str, size: &str) {
    let mut ffmpeg = tools::command("ffmpeg").unwrap();
    success(
        ffmpeg
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                &format!("color={color}:size={size}:rate=10"),
                "-f",
                "lavfi",
                "-i",
                &format!("sine=frequency={tone}:sample_rate=44100"),
                "-t",
                "0.5",
                "-c:v",
                "mpeg4",
                "-c:a",
                "aac",
            ])
            .arg(path),
    );
}

fn packets(path: &Path, track: &str) -> Vec<String> {
    let mut probe = tools::command("ffprobe").unwrap();
    let json = success(
        probe
            .args([
                "-v",
                "error",
                "-select_streams",
                track,
                "-show_packets",
                "-show_data_hash",
                "sha256",
                "-show_entries",
                "packet=data_hash",
                "-of",
                "json",
            ])
            .arg(path),
    );
    let data: Value = serde_json::from_slice(&json).unwrap();
    data["packets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["data_hash"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
#[ignore = "requires ffmpeg and ffprobe"]
fn combines_in_order_without_reencoding_or_overwriting() {
    let root = tempfile::tempdir().unwrap();
    let a = root.path().join("part 'one'\nvideo.mp4");
    let b = root.path().join("片段 two.mp4");
    let out = root.path().join("Result.mp4");
    clip(&a, "red", "220", "96x64");
    clip(&b, "blue", "440", "96x64");
    let inputs = [&b, &a].map(|p| Source {
        path: p.to_owned(),
        inode: None,
        video: String::new(),
    });
    let original = fs::read(&a).unwrap();
    export(&inputs, &out, false, || false).unwrap();
    for track in ["v", "a"] {
        let mut expected = packets(&b, track);
        let second = packets(&a, track);
        assert_ne!(expected, second);
        expected.extend(second);
        assert_eq!(packets(&out, track), expected);
    }
    assert!(export(&inputs, &a, false, || false).is_err());
    assert!(export(&inputs, &out, false, || false).is_err());
    assert_eq!(fs::read(&a).unwrap(), original);

    let other = root.path().join("incompatible.mp4");
    clip(&other, "blue", "440", "128x72");
    let rejected = root.path().join("rejected.mp4");
    let mismatch = [
        Source {
            path: a,
            inode: None,
            video: String::new(),
        },
        Source {
            path: other,
            inode: None,
            video: String::new(),
        },
    ];
    assert!(
        export(&mismatch, &rejected, false, || false)
            .unwrap_err()
            .contains("width 96 vs 128")
    );
    assert!(!rejected.exists());
    assert!(export(&inputs, &rejected, false, || true).is_err());
    assert!(!rejected.exists());
    assert!(
        fs::read_dir(root.path())
            .unwrap()
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().starts_with(".tubedrawer-"))
    );
}
