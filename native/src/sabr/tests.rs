use super::*;
use crate::{
    media,
    source::{Source, sabr_plan},
};
use serde_json::json;
use std::{fs, path::Path};
use tiny_http::{Header as HttpHeader, Response, Server};

const VIDEO: &str = "9CizY2XBcno";
fn selection() -> Result<Box<Selection>> {
    let p = json!({"streamingData":{"serverAbrStreamingUrl":"https://media.googlevideo.com/playback?cver=test","adaptiveFormats":[
        {"itag":248,"width":1920,"height":1080,"mimeType":"video/webm; codecs=\"vp9\""},
        {"itag":247,"width":1280,"height":720,"mimeType":"video/webm; codecs=\"vp9\""},
        {"itag":251,"mimeType":"audio/webm; codecs=\"opus\""}]},
        "playerConfig":{"mediaCommonConfig":{"mediaUstreamerRequestConfig":{"videoPlaybackUstreamerConfig":"Y29uZmln"}}}});
    let p = sabr_plan(&p, VIDEO, 720)?.unwrap();
    assert_eq!(p.resolution, 720);
    let Source::Sabr(offer) = p.video else {
        panic!()
    };
    assert_eq!(offer.config, b"config");
    Ok(offer)
}
// UMP size encoding used by the independent fixture server.
fn frame(body: &mut Vec<u8>, kind: u8, part: &[u8]) {
    body.push(kind);
    match part.len() {
        n @ 0..128 => body.push(n as u8),
        n @ 128..16384 => body.extend([0x80 | (n & 63) as u8, (n >> 6) as u8]),
        n => {
            body.push(0xf0);
            body.extend((n as u32).to_le_bytes());
        }
    }
    body.extend(part);
}
fn segment(body: &mut Vec<u8>, format: &Format, number: u32, bytes: &[u8], id: u8) {
    let header = Header {
        id: Some(id.into()),
        video: VIDEO.into(),
        itag: format.itag,
        seq: Some(number),
        init: number == 0,
        start: Some(u64::from(number.saturating_sub(1)) * 1500),
        duration: Some(1500),
        length: Some(bytes.len() as u64),
        ..Default::default()
    };
    frame(body, 20, &header.encode_to_vec());
    let mut data = vec![id];
    data.extend(bytes);
    frame(body, 21, &data);
    frame(body, 22, &[id]);
}
#[test]
fn sabr_only_player_transfers_both_tracks_across_requests() -> Result<()> {
    let mut offer = selection()?;
    let server = Server::http("127.0.0.1:0").unwrap();
    offer.endpoint = Url::parse(&format!(
        "http://{}/videoplayback?cver=test",
        server.server_addr()
    ))?;
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/native");
    let video = fs::read(fixtures.join("video.mp4"))?;
    let audio = fs::read(fixtures.join("audio.webm"))?;
    let mut output_video = Vec::new();
    let mut output_audio = Vec::new();
    let mut bytes = 0;
    std::thread::scope(|scope| -> Result<()> {
        let worker = scope.spawn(|| -> Result<()> {
            for n in 0..2 {
                let mut req = server
                    .recv_timeout(Duration::from_secs(3))?
                    .context("Missing SABR POST")?;
                assert_eq!(req.method().as_str(), "POST");
                assert!(req.url().ends_with(&format!("rn={n}")));
                let mut raw = Vec::new();
                req.as_reader().read_to_end(&mut raw)?;
                let request = Request::decode(&*raw)?;
                assert_eq!(request.video.itag, 247);
                assert_eq!(request.audio.itag, 251);
                assert_eq!(request.config, b"config");
                assert_eq!(request.state.time, 1500 * n);
                let mut body = Vec::new();
                let status = if n == 0 { 2 } else { 1 };
                frame(
                    &mut body,
                    58,
                    &Protection {
                        status,
                        max_retries: Some(1),
                    }
                    .encode_to_vec(),
                );
                if n == 1 {
                    assert_eq!(request.initialized.len(), 2);
                    assert!(
                        request
                            .buffered
                            .iter()
                            .all(|r| r.first == 1 && r.last == 1 && r.duration == 1500)
                    );
                    assert_eq!(request.buffered.len(), 2);
                    assert_eq!(
                        request.context.cookie.as_deref(),
                        Some(b"fixture-session".as_slice())
                    );
                }
                for (id, format, track) in [(0, &offer.video, &video), (1, &offer.audio, &audio)] {
                    if n == 0 {
                        frame(
                            &mut body,
                            42,
                            &Init {
                                video: VIDEO.into(),
                                format: Some(format.clone()),
                                final_seq: Some(2),
                            }
                            .encode_to_vec(),
                        );
                        segment(&mut body, format, 0, &track[..40], id);
                    }
                    segment(&mut body, format, 1, &track[40..track.len() / 2], id);
                    if n == 1 {
                        segment(&mut body, format, 2, &track[track.len() / 2..], id);
                    }
                }
                frame(
                    &mut body,
                    35,
                    &Policy {
                        cookie: Some(b"fixture-session".to_vec()),
                        backoff: 0,
                    }
                    .encode_to_vec(),
                );
                req.respond(Response::from_data(body).with_header(
                    HttpHeader::from_bytes("Content-Type", "application/vnd.yt-ump").unwrap(),
                ))?;
            }
            Ok(())
        });
        download(
            &Http::local()?,
            &offer,
            &mut output_video,
            &mut output_audio,
            &mut |n| bytes += n,
        )?;
        worker.join().unwrap()
    })?;
    assert_eq!(bytes, (video.len() + audio.len()) as u64);
    assert_eq!(output_video, video);
    assert_eq!(output_audio, audio);
    let dir = tempfile::tempdir()?;
    let v = dir.path().join("video");
    let a = dir.path().join("audio");
    let out = dir.path().join("result.mp4");
    fs::write(&v, output_video)?;
    fs::write(&a, output_audio)?;
    media::merge(&v, &a, &out)?;
    media::validate(&out, 3)?;
    Ok(())
}
#[test]
fn rejects_verification_and_truncated_segments() -> Result<()> {
    let offer = selection()?;
    let mut v = Vec::new();
    let mut a = Vec::new();
    let mut session = Session {
        video_id: VIDEO,
        tracks: [
            Track::new(&offer.video, &mut v),
            Track::new(&offer.audio, &mut a),
        ],
        cookie: None,
        backoff: 0,
        redirect: None,
        pending_budget: None,
    };
    let pending_with_next_request = [58, 4, 8, 2, 16, 1, 35, 0];
    session.consume(pending_with_next_request.as_slice(), &mut |_| {})?;
    assert!(
        session
            .consume(pending_with_next_request.as_slice(), &mut |_| {})
            .unwrap_err()
            .is::<VerificationRequired>()
    );
    let err = session
        .consume([58, 2, 8, 3].as_slice(), &mut |_| {})
        .unwrap_err();
    assert!(err.is::<VerificationRequired>());
    let mut body = Vec::new();
    segment(&mut body, &offer.video, 0, b"init", 0);
    body.pop();
    assert!(session.consume(body.as_slice(), &mut |_| {}).is_err());
    Ok(())
}
