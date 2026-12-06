mod hls;
mod http;
mod media;
mod sabr;
mod source;
use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use source::Source;
use std::{
    env,
    fs::File,
    io::{BufWriter, Write},
    os::unix::process::CommandExt,
    path::Path,
    process::Command,
    time::Instant,
};

fn playlist(id: &str) -> Result<()> {
    let worker = env::current_exe()?;
    let name = worker.file_name().unwrap_or_default().to_string_lossy();
    let suffix = name.strip_prefix("tubedrawer-worker").unwrap_or("");
    let path = worker.with_file_name(format!("tubedrawer-helper{suffix}"));
    Err(Command::new(path).arg(id).exec()).context("Starting the packaged media helper")
}
fn download(id: &str, quality: &str, dir: &Path) -> Result<()> {
    let cap = match quality {
        "best" => u64::MAX,
        "720" => 720,
        "1080" => 1080,
        _ => bail!("Unknown quality"),
    };
    let http = http::Http::new()?;
    let vid = source::discover(&http, id, cap)?;
    let plan = vid.plan;
    println!(
        "{}",
        json!({"kind":"metadata","title":vid.title,"author":vid.author,"resolution":plan.resolution,"extension":"mp4","total":0})
    );
    let mut bytes = 0;
    let mut last = Instant::now();
    let mut progress = |n: u64| {
        bytes += n;
        if last.elapsed().as_millis() >= 250 {
            println!("{}", json!({"kind":"progress","bytes":bytes,"total":0}));
            last = Instant::now();
        }
    };
    let v = dir.join("video.part");
    let a = dir.join("audio.part");
    for (src, path) in [(Some(&plan.video), &v), (plan.audio.as_ref(), &a)] {
        let Some(src) = src else { continue };
        let mut out = BufWriter::new(File::create_new(path)?);
        match src {
            Source::Sabr(offer) => {
                let mut audio = BufWriter::new(File::create_new(&a)?);
                sabr::download(&http, offer, &mut out, &mut audio, &mut progress)?;
                audio.flush()?;
                out.flush()?;
            }
            Source::Direct(url) => {
                http.copy(url, None, &mut out, &mut progress)?;
                out.flush()?;
            }
            Source::Hls(url) => {
                let segments = hls::download(&http, url, &mut out, &mut progress)?;
                out.flush()?;
                drop(out);
                if media::signature(path)?[0] == 0x47 {
                    media::normalize_transport_stream(path, &segments)?;
                }
            }
        }
    }
    println!("{}", json!({"kind":"progress","bytes":bytes,"total":bytes}));
    println!("{}", json!({"kind":"stage","stage":"Merging"}));
    let audio = if plan.audio.is_some() || matches!(plan.video, Source::Sabr(_)) {
        &a
    } else {
        &v
    };
    let target = dir.join("result.mp4");
    media::merge(&v, audio, &target)?;
    println!("{}", json!({"kind":"stage","stage":"Validating"}));
    media::validate(&target, vid.duration)?;
    println!("{}", json!({"kind":"ready","extension":"mp4"}));
    Ok(())
}
fn main() -> std::process::ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    let run = || -> Result<()> {
        match args.as_slice() {
            [cmd, id] if cmd == "playlist" => playlist(id),
            [cmd, dir] if cmd == "--self-test" => {
                let temp = tempfile::tempdir()?;
                let target = temp.path().join("result.mp4");
                let fixtures = Path::new(dir);
                media::merge(
                    &fixtures.join("video.mp4"),
                    &fixtures.join("audio.m4a"),
                    &target,
                )?;
                media::validate(&target, 3)?;
                println!(
                    "{}",
                    json!({"kind":"verified","tracks":["video","audio"],"duration":3})
                );
                Ok(())
            }
            [cmd, id, q, dir] if cmd == "download" => {
                ensure!(
                    Path::new(dir).is_dir(),
                    "Missing download staging directory"
                );
                download(id, q, Path::new(dir))
            }
            _ => bail!(
                "Expected download VIDEO_ID QUALITY STAGING_DIRECTORY, playlist PLAYLIST_ID or --self-test FIXTURES"
            ),
        }
    };
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            println!(
                "{}",
                json!({"kind":"error","message":format!("{e:#}"), "code":e.is::<http::VerificationRequired>().then_some("verification_rejected")})
            );
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod transfer_test;
