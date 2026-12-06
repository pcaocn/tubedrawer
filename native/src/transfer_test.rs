use crate::{hls, http::Http, media, source::Source};
use anyhow::{Context, Result};
use std::{fs::File, path::Path, thread, time::Duration};
use tiny_http::{Header, Response, Server};
use url::Url;

// VP9 fMP4 video split at moof boundaries, plus an independent Opus/WebM track.
#[test]
fn download_hls_ranges_and_webm_audio_to_mp4() -> Result<()> {
    let server = Server::http("127.0.0.1:0").unwrap();
    let base = Url::parse(&format!("http://{}/", server.server_addr()))?;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/native");
    let video = std::fs::read(fixture.join("video.mp4"))?;
    let audio = std::fs::read(fixture.join("audio.webm"))?;
    let server_thread = thread::spawn(move || {
        for _ in 0..7 {
            let req = server
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .unwrap();
            let response=match req.url() {
                "/master.m3u8"=>Response::from_data(b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=90000,RESOLUTION=160x90,CODECS=\"vp09\"\nvideo.m3u8\n".to_vec()),
                "/video.m3u8"=>Response::from_data(b"#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:1\n#EXT-X-MAP:URI=\"data\",BYTERANGE=\"774@0\"\n#EXTINF:1,\n#EXT-X-BYTERANGE:6829@774\ndata\n#EXTINF:1,\n#EXT-X-BYTERANGE:7264\ndata\n#EXTINF:1,\n#EXT-X-BYTERANGE:6993\ndata\n#EXT-X-ENDLIST\n".to_vec()),
                "/data"=>{
                    let r=req.headers().iter().find(|h|h.field.equiv("range")).unwrap().value.as_str();
                    let (a,b)=r.strip_prefix("bytes=").unwrap().split_once('-').unwrap();
                    let (a,b)=(a.parse::<usize>().unwrap(),b.parse::<usize>().unwrap());
                    Response::from_data(video[a..=b].to_vec()).with_status_code(206).with_header(Header::from_bytes("Content-Range",format!("bytes {a}-{b}/{}",video.len())).unwrap())
                }
                "/audio"=>Response::from_data(audio.clone()),
                other=>panic!("Unexpected path {other}")
            };
            req.respond(response).unwrap();
        }
    });
    let http = Http::local()?;
    let plan = hls::select(
        &http,
        &base.join("master.m3u8")?,
        720,
        Some(Source::Direct(base.join("audio")?)),
    )?
    .context("Missing rendition")?;
    let temp = tempfile::tempdir()?;
    let v = temp.path().join("video");
    let a = temp.path().join("audio");
    let out = temp.path().join("result.mp4");
    let Source::Hls(playlist) = plan.video else {
        panic!()
    };
    hls::download(&http, &playlist, &mut File::create(&v)?, &mut |_| {})?;
    let Some(Source::Direct(audio_url)) = plan.audio else {
        panic!()
    };
    http.copy(&audio_url, None, &mut File::create(&a)?, &mut |_| {})?;
    server_thread.join().unwrap();
    media::merge(&v, &a, &out)?;
    media::validate(&out, 3)?;
    let encoded = std::fs::read(&out)?;
    let header = encoded
        .windows(4)
        .position(|tag| tag == b"dOps")
        .context("Missing MP4 Opus configuration")?
        + 4;
    assert_eq!(
        &encoded[header..header + 11],
        &[0, 1, 1, 56, 0, 0, 93, 192, 0, 0, 0]
    );
    // Optional independent decoder and packet hash comparison for development.
    if let Some(keep) = std::env::var_os("TUBEDRAWER_TEST_OUTPUT") {
        let mut target = File::create_new(keep)?;
        std::io::copy(&mut File::open(out)?, &mut target)?;
    }
    Ok(())
}
