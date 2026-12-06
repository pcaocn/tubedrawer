use crate::{
    http::Http,
    source::{Plan, Source},
};
use anyhow::{Context, Result, bail, ensure};
use m3u8_rs::{AlternativeMediaType, ByteRange, Playlist};
use std::io::Write;
use url::Url;

fn parse(bytes: &[u8]) -> Result<Playlist> {
    m3u8_rs::parse_playlist_res(bytes).map_err(|_| anyhow::anyhow!("Invalid HLS playlist"))
}
pub fn select(http: &Http, url: &Url, cap: u64, external: Option<Source>) -> Result<Option<Plan>> {
    let (base, bytes) = http.document(url)?;
    let Playlist::MasterPlaylist(master) = parse(&bytes)? else {
        bail!("Expected an HLS master playlist")
    };
    ensure!(
        master.session_key.is_empty(),
        "Encrypted HLS is unsupported"
    );
    let mut plans = Vec::new();
    for v in master.variants.iter().filter(|v| !v.is_i_frame) {
        let Some(r) = &v.resolution else { continue };
        let resolution = r.width.min(r.height);
        if resolution == 0 || resolution > cap {
            continue;
        }
        let audio = if let Some(group) = &v.audio {
            let Some(audio) = master
                .alternatives
                .iter()
                .filter(|a| a.media_type == AlternativeMediaType::Audio && &a.group_id == group)
                .max_by_key(|a| (a.default, a.autoselect))
            else {
                continue;
            };
            audio
                .uri
                .as_ref()
                .map(|uri| base.join(uri).map(Source::Hls))
                .transpose()?
        } else {
            let codecs = v.codecs.as_deref().unwrap_or("");
            if codecs.is_empty()
                || ["mp4a", "opus", "ac-3", "ec-3"]
                    .iter()
                    .any(|s| codecs.contains(s))
            {
                None
            } else if external.is_some() {
                external.clone()
            } else {
                continue;
            }
        };
        plans.push(Plan {
            video: Source::Hls(base.join(&v.uri)?),
            audio,
            resolution,
            fps: v.frame_rate.unwrap_or(0.0).round() as u64,
            bitrate: v.bandwidth,
        });
    }
    Ok(plans.into_iter().max_by_key(Plan::rank))
}
fn range(
    spec: Option<&ByteRange>,
    url: &Url,
    previous: &mut Option<(Url, u64)>,
) -> Result<Option<(u64, u64)>> {
    let Some(spec) = spec else {
        *previous = None;
        return Ok(None);
    };
    let start = spec
        .offset
        .or_else(|| previous.as_ref().filter(|(u, _)| u == url).map(|(_, s)| *s))
        .context("Implicit HLS range has no preceding range in this resource")?;
    let next = start
        .checked_add(spec.length)
        .filter(|&n| n > start)
        .context("Invalid HLS byte range")?;
    *previous = Some((url.clone(), next));
    Ok(Some((start, next - 1)))
}
pub struct Segment {
    pub seconds: f32,
    pub bytes: u64,
}

pub fn download(
    http: &Http,
    url: &Url,
    out: &mut impl Write,
    progress: &mut impl FnMut(u64),
) -> Result<Vec<Segment>> {
    let (base, bytes) = http.document(url)?;
    let Playlist::MediaPlaylist(media) = parse(&bytes)? else {
        bail!("Expected an HLS media playlist")
    };
    ensure!(
        media.end_list && !media.i_frames_only && !media.segments.is_empty(),
        "Expected a complete on-demand HLS playlist"
    );
    let mut previous = None;
    let mut init = None;
    let mut segments = Vec::with_capacity(media.segments.len());
    for seg in &media.segments {
        ensure!(
            seg.key.is_none() && !seg.discontinuity,
            "Encrypted or discontinuous HLS is unsupported"
        );
        if let Some(map) = &seg.map {
            if init.as_ref() != Some(map) {
                ensure!(init.is_none(), "HLS initialization changed mid-stream");
                let url = base.join(&map.uri)?;
                http.copy(
                    &url,
                    range(map.byte_range.as_ref(), &url, &mut None)?,
                    out,
                    progress,
                )?;
                init = Some(map.clone());
            }
        }
        let mut bytes = 0;
        let url = base.join(&seg.uri)?;
        http.copy(
            &url,
            range(seg.byte_range.as_ref(), &url, &mut previous)?,
            out,
            &mut |n| {
                bytes += n;
                progress(n);
            },
        )?;
        segments.push(Segment {
            seconds: seg.duration,
            bytes,
        });
    }
    Ok(segments)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn byte_ranges_follow_the_same_resource() {
        let a = Url::parse("https://example.org/a").unwrap();
        let b = a.join("b").unwrap();
        let mut prev = None;
        let mut spec = ByteRange {
            length: 8,
            offset: Some(4),
        };
        assert_eq!(range(Some(&spec), &a, &mut prev).unwrap(), Some((4, 11)));
        spec.offset = None;
        assert_eq!(range(Some(&spec), &a, &mut prev).unwrap(), Some((12, 19)));
        assert!(range(Some(&spec), &b, &mut prev).is_err());
    }
}
