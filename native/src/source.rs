use crate::{hls, http::Http};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use url::Url;

#[derive(Clone)]
pub enum Source {
    Direct(Url),
    Hls(Url),
    Sabr(Box<crate::sabr::Selection>),
}
pub struct Plan {
    pub video: Source,
    pub audio: Option<Source>,
    pub resolution: u64,
    pub fps: u64,
    pub bitrate: u64,
}
impl Plan {
    pub fn rank(&self) -> (u64, u64, u64) {
        (self.resolution, self.fps, self.bitrate)
    }
}
pub struct Video {
    pub title: String,
    pub author: String,
    pub duration: u64,
    pub plan: Plan,
}

fn player(html: &[u8], id: &str) -> Result<Value> {
    let page = std::str::from_utf8(html)?;
    for marker in [
        "ytInitialPlayerResponse =",
        "ytInitialPlayerResponse=",
        "window[\"ytInitialPlayerResponse\"] =",
    ] {
        for (index, _) in page.match_indices(marker) {
            let tail = page[index + marker.len()..].trim_start();
            if !tail.starts_with('{') {
                continue;
            }
            if let Some(Ok(v)) = serde_json::Deserializer::from_str(tail)
                .into_iter::<Value>()
                .next()
            {
                if v.pointer("/videoDetails/videoId")
                    .and_then(Value::as_str)
                    .is_some_and(|v| v != id)
                {
                    continue;
                }
                ensure!(
                    v.pointer("/playabilityStatus/status")
                        .and_then(Value::as_str)
                        == Some("OK"),
                    "YouTube returned player status {}",
                    v.pointer("/playabilityStatus/status")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown")
                        .chars()
                        .take(48)
                        .collect::<String>()
                );
                ensure!(
                    v.pointer("/videoDetails/videoId").and_then(Value::as_str) == Some(id),
                    "Player response is missing the requested video"
                );
                return Ok(v);
            }
        }
    }
    bail!("YouTube returned no player response for this video")
}
fn url(f: &Value, key: &str) -> Option<Url> {
    Url::parse(f.get(key)?.as_str()?)
        .ok()
        .filter(crate::http::allowed)
}
fn num(f: &Value, k: &str) -> u64 {
    f[k].as_u64().unwrap_or(0)
}
fn usable(f: &Value) -> bool {
    f.get("drmTrackType").is_none()
        && !f["drmFamilies"].as_array().is_some_and(|a| !a.is_empty())
        && f["type"].as_str() != Some("FORMAT_STREAM_TYPE_OTF")
}
fn formats<'a>(data: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    data[key]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| usable(f))
}
fn select_direct(data: &Value, cap: u64) -> (Option<Plan>, Option<Source>) {
    let audio = formats(data, "adaptiveFormats")
        .filter(|f| {
            f["mimeType"]
                .as_str()
                .is_some_and(|s| s.starts_with("audio/mp4") || s.contains("opus"))
        })
        .filter_map(|f| {
            Some((
                (
                    f.pointer("/audioTrack/audioIsDefault")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    num(f, "bitrate"),
                ),
                Source::Direct(url(f, "url")?),
            ))
        })
        .max_by_key(|(rank, _)| *rank)
        .map(|(_, s)| s);
    let plan = [("formats", true), ("adaptiveFormats", false)]
        .into_iter()
        .flat_map(|(key, combined)| formats(data, key).map(move |f| (f, combined)))
        .filter_map(|(f, combined)| {
            let mime = f["mimeType"].as_str()?;
            if !mime.starts_with("video/mp4")
                && !(mime.starts_with("video/webm")
                    && (mime.contains("vp9") || mime.contains("vp09") || mime.contains("av01")))
            {
                return None;
            }
            let resolution = num(f, "width").min(num(f, "height"));
            if resolution == 0 || resolution > cap || (!combined && audio.is_none()) {
                return None;
            }
            Some(Plan {
                video: Source::Direct(url(f, "url")?),
                audio: if combined { None } else { audio.clone() },
                resolution,
                fps: num(f, "fps"),
                bitrate: num(f, "bitrate"),
            })
        })
        .max_by_key(Plan::rank);
    (plan, audio)
}
pub(super) fn sabr_plan(player: &Value, id: &str, cap: u64) -> Result<Option<Plan>> {
    use crate::sabr::{Format, Selection};
    use base64::{
        Engine,
        engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD},
    };
    let data = &player["streamingData"];
    let Some(endpoint) = url(data, "serverAbrStreamingUrl") else {
        return Ok(None);
    };
    let format_id = |f: &Value| {
        Some(Format {
            itag: u32::try_from(f["itag"].as_u64()?).ok()?,
            modified: f["lastModified"]
                .as_str()
                .and_then(|s| s.parse().ok())
                .or(f["lastModified"].as_u64()),
            tags: f["xtags"].as_str().map(str::to_owned),
        })
    };
    let mut videos = Vec::new();
    let mut audios = Vec::new();
    for f in formats(data, "adaptiveFormats") {
        let Some(format) = format_id(f) else { continue };
        let mime = f["mimeType"].as_str().unwrap_or("");
        let resolution = num(f, "width").min(num(f, "height"));
        if (mime.starts_with("video/mp4")
            || (mime.starts_with("video/webm")
                && ["vp9", "vp09", "av01"]
                    .iter()
                    .any(|codec| mime.contains(codec))))
            && resolution > 0
            && resolution <= cap
        {
            videos.push(((resolution, num(f, "fps"), num(f, "bitrate")), format));
        } else if mime.starts_with("audio/mp4")
            || (mime.starts_with("audio/webm") && mime.contains("opus"))
        {
            let default = f
                .pointer("/audioTrack/audioIsDefault")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            audios.push(((default, num(f, "bitrate")), format));
        }
    }
    let Some(((resolution, fps, bitrate), video)) = videos.into_iter().max_by_key(|(key, _)| *key)
    else {
        return Ok(None);
    };
    let Some((_, audio)) = audios.into_iter().max_by_key(|(key, _)| *key) else {
        return Ok(None);
    };
    let media = &player["playerConfig"]["mediaCommonConfig"]["mediaUstreamerRequestConfig"];
    let config = media["videoPlaybackUstreamerConfig"]
        .as_str()
        .filter(|s| !s.is_empty())
        .context("YouTube offered SABR without a playback configuration")?
        .trim_end_matches('=');
    let web_version = endpoint
        .query_pairs()
        .find(|(k, _)| k == "cver")
        .map(|(_, v)| v.into_owned())
        .or_else(|| {
            player
                .pointer("/responseContext/serviceTrackingParams")?
                .as_array()?
                .iter()
                .filter_map(|s| s["params"].as_array())
                .flatten()
                .find(|p| p["key"] == "cver")?
                .get("value")?
                .as_str()
                .map(str::to_owned)
        });
    let config = URL_SAFE_NO_PAD
        .decode(config)
        .or_else(|_| STANDARD_NO_PAD.decode(config))
        .context("Invalid SABR playback configuration")?;
    Ok(Some(Plan {
        video: Source::Sabr(Box::new(Selection {
            resolution: u32::try_from(resolution)?,
            web_version,
            endpoint,
            config,
            video_id: id.to_owned(),
            video,
            audio,
        })),
        audio: None,
        resolution,
        fps,
        bitrate,
    }))
}
pub fn discover(http: &Http, id: &str, cap: u64) -> Result<Video> {
    ensure!(
        id.len() == 11
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
        "Invalid video ID"
    );
    let (_, html) = http.document(&Url::parse(&format!(
        "https://www.youtube.com/watch?v={id}"
    ))?)?;
    let p = player(&html, id)?;
    let details = &p["videoDetails"];
    let duration = details["lengthSeconds"]
        .as_str()
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|s| *s > 0)
        .context("Expected an on-demand video with a duration")?;
    let data = &p["streamingData"];
    let (mut best, audio) = select_direct(data, cap);
    if let Some(hls) = url(data, "hlsManifestUrl") {
        match hls::select(http, &hls, cap, audio) {
            Ok(Some(plan)) if best.as_ref().is_none_or(|b| plan.rank() > b.rank()) => {
                best = Some(plan)
            }
            Err(e) if best.is_none() => return Err(e),
            _ => (),
        }
    }
    if best.is_none() {
        best = sabr_plan(&p, id, cap)?;
    }
    let plan =
        best.context("YouTube offered no supported video and audio pair at this quality.")?;
    Ok(Video {
        title: details["title"].as_str().unwrap_or(id).into(),
        author: details["author"].as_str().unwrap_or("").into(),
        duration,
        plan,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn selection_honors_portrait_cap_and_requires_real_urls() {
        let clip = |size: u64| json!({"mimeType":"video/mp4","width":size,"height":size*2,"url":"https://cdn.googlevideo.com/video"});
        let mut fake = clip(720);
        fake["url"] = json!("https://unrelated.example/video");
        let data = json!({"formats":[clip(360),fake],"adaptiveFormats":[clip(1080),clip(720),{"mimeType":"audio/webm; codecs=\"opus\"","url":"https://cdn.googlevideo.com/audio"}]});
        let plan = select_direct(&data, 720).0.unwrap();
        assert_eq!(plan.resolution, 720);
        assert!(plan.audio.is_some());
        assert_eq!(select_direct(&data, u64::MAX).0.unwrap().resolution, 1080);
    }
    #[test]
    fn parser_handles_nested_json_and_trailing_script() {
        let p=br#"var ytInitialPlayerResponse = {"videoDetails":{"videoId":"abcdefghijk","title":"} and {"},"playabilityStatus":{"status":"OK"}}; more"#;
        assert!(player(p, "abcdefghijk").is_ok());
        assert!(player(p, "wrongid1234").is_err());
    }
}
