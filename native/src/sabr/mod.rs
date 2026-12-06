mod wire;
use crate::http::{Http, VerificationRequired};
use anyhow::{Context, Result, bail, ensure};
use prost::Message;
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    time::Duration,
};
use url::Url;
pub use wire::Format;
use wire::*;

#[derive(Clone)]
pub struct Selection {
    pub endpoint: Url,
    pub web_version: Option<String>,
    pub resolution: u32,
    pub config: Vec<u8>,
    pub video_id: String,
    pub video: Format,
    pub audio: Format,
}
struct Track<'a> {
    format: &'a Format,
    out: &'a mut dyn Write,
    initialized: bool,
    buffered: Option<Buffered>,
    final_seq: Option<u32>,
    pending: bool,
}
impl<'a> Track<'a> {
    fn new(format: &'a Format, out: &'a mut dyn Write) -> Self {
        Self {
            format,
            out,
            initialized: false,
            buffered: None,
            final_seq: None,
            pending: false,
        }
    }
    fn complete(&self) -> bool {
        self.initialized
            && self
                .buffered
                .as_ref()
                .is_some_and(|r| Some(r.last) == self.final_seq)
    }
    fn end(&self) -> u64 {
        self.buffered.as_ref().map_or(0, |r| r.start + r.duration)
    }
}
struct Pending {
    track: usize,
    header: Header,
    duplicate: bool,
    size: u64,
}

fn number(input: &mut impl Read) -> Result<u32> {
    let mut first = [0];
    input.read_exact(&mut first)?;
    let n = (first[0].leading_ones() as usize).min(4);
    if n == 0 {
        return Ok(first[0] as u32);
    }
    let mut rest = [0; 4];
    input.read_exact(&mut rest[..n])?;
    if n == 4 {
        return Ok(u32::from_le_bytes(rest));
    }
    let bits = 7 - n;
    Ok(u32::from(first[0] & ((1 << bits) - 1)) | (u32::from_le_bytes(rest) << bits))
}
fn match_format(expected: &Format, received: &Format) -> bool {
    expected.itag == received.itag
        && (expected.modified.is_none()
            || received.modified.is_none()
            || expected.modified == received.modified)
        && expected.tags.as_deref().unwrap_or("") == received.tags.as_deref().unwrap_or("")
}
fn commit(track: &mut Track, part: &Pending) -> Result<()> {
    let h = &part.header;
    ensure!(
        part.size > 0 && h.length.is_none_or(|n| n == 0 || n == part.size),
        "Incomplete SABR segment"
    );
    track.pending = false;
    if part.duplicate {
        return Ok(());
    }
    if h.init {
        track.initialized = true;
        return Ok(());
    }
    let seq = h.seq.context("SABR media segment has no sequence number")?;
    let millis = |ticks: u64, scale: u32| ticks.checked_mul(1000)?.checked_div(u64::from(scale));
    let start = h
        .start
        .or_else(|| h.range.as_ref().and_then(|r| millis(r.start, r.scale)))
        .unwrap_or(track.end());
    let duration = h
        .duration
        .filter(|d| *d > 0)
        .or_else(|| h.range.as_ref().and_then(|r| millis(r.duration, r.scale)))
        .context("Missing SABR segment duration")?;
    let end = start
        .checked_add(duration)
        .context("Invalid segment timestamp")?;
    let range = track.buffered.get_or_insert_with(|| Buffered {
        format: track.format.clone(),
        start,
        duration: 0,
        first: seq,
        last: seq,
    });
    range.last = seq;
    range.duration = end
        .checked_sub(range.start)
        .context("Invalid SABR segment order")?;
    Ok(())
}
struct Session<'a> {
    video_id: &'a str,
    tracks: [Track<'a>; 2],
    cookie: Option<Vec<u8>>,
    redirect: Option<Url>,
    backoff: u32,
    pending_budget: Option<u32>,
}
impl Session<'_> {
    fn consume(&mut self, input: impl Read, progress: &mut impl FnMut(u64)) -> Result<()> {
        let mut input = BufReader::new(input);
        let mut parts: HashMap<u8, Pending> = HashMap::new();
        let mut scratch = [0u8; 65536];
        let mut next_request_offered = false;
        while !input.fill_buf()?.is_empty() {
            let kind = number(&mut input)?;
            let size = number(&mut input)? as usize;
            if kind == 21 {
                ensure!(size >= 1, "Empty SABR media part");
                let mut key = [0];
                input.read_exact(&mut key)?;
                let part = parts
                    .get_mut(&key[0])
                    .context("Unexpected SABR media identifier")?;
                let mut remaining = size - 1;
                while remaining > 0 {
                    let n = remaining.min(scratch.len());
                    input.read_exact(&mut scratch[..n])?;
                    if !part.duplicate {
                        self.tracks[part.track].out.write_all(&scratch[..n])?;
                        progress(n as u64);
                    }
                    part.size += n as u64;
                    remaining -= n;
                }
                continue;
            }
            ensure!(size <= 4 * 1024 * 1024, "Oversized SABR control message");
            let mut data = vec![0; size];
            input.read_exact(&mut data)?;
            match kind {
                42 => {
                    let init = Init::decode(&*data)?;
                    ensure!(
                        init.video == self.video_id,
                        "Unexpected video in SABR metadata"
                    );
                    if let Some(t) = self.tracks.iter_mut().find(|t| {
                        init.format
                            .as_ref()
                            .is_some_and(|f| match_format(t.format, f))
                    }) {
                        if let Some(n) = init.final_seq {
                            ensure!(
                                t.final_seq.is_none_or(|prev| prev == n),
                                "SABR stream length changed"
                            );
                            t.final_seq = Some(n);
                        }
                    }
                }
                20 => {
                    let h = Header::decode(&*data)?;
                    ensure!(
                        h.video == self.video_id && h.compression == 0 && h.offset == 0,
                        "Unexpected or partial SABR media header"
                    );
                    let fallback = Format {
                        itag: h.itag,
                        modified: h.modified,
                        tags: h.tags.clone(),
                    };
                    let format = h.format.as_ref().unwrap_or(&fallback);
                    let i = self
                        .tracks
                        .iter()
                        .position(|t| match_format(t.format, format))
                        .context("SABR delivered a different rendition")?;
                    let id = u8::try_from(h.id.unwrap_or(0))?;
                    let t = &mut self.tracks[i];
                    ensure!(
                        !t.pending && !parts.contains_key(&id),
                        "Overlapping SABR segments"
                    );
                    let duplicate = if h.init {
                        t.initialized
                    } else {
                        ensure!(t.initialized, "SABR media arrived before initialization");
                        let n = h.seq.context("Missing SABR segment number")?;
                        if let Some(r) = &t.buffered {
                            ensure!(n <= r.last.saturating_add(1), "Missing SABR segment");
                            n <= r.last
                        } else {
                            ensure!(n <= 1, "Missing opening SABR segment");
                            false
                        }
                    };
                    t.pending = true;
                    parts.insert(
                        id,
                        Pending {
                            track: i,
                            header: h,
                            duplicate,
                            size: 0,
                        },
                    );
                }
                22 => {
                    ensure!(size == 1, "Invalid SABR segment end");
                    let p = parts
                        .remove(&data[0])
                        .context("Unexpected SABR segment end")?;
                    commit(&mut self.tracks[p.track], &p)?;
                }
                35 => {
                    let policy = Policy::decode(&*data)?;
                    next_request_offered = true;
                    self.cookie = policy.cookie;
                    self.backoff = policy.backoff;
                }
                43 => {
                    let target = Url::parse(&Redirect::decode(&*data)?.url)?;
                    ensure!(crate::http::allowed(&target), "Unexpected SABR redirect");
                    self.redirect = Some(target);
                }
                44 => {
                    let error = PlaybackError::decode(&*data)?;
                    let kind = if !error.kind.is_empty()
                        && error.kind.len() <= 64
                        && error
                            .kind
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    {
                        error.kind.as_str()
                    } else {
                        "unknown"
                    };
                    let code = error
                        .code
                        .map_or_else(|| "unspecified".to_owned(), |c| c.to_string());
                    bail!("YouTube returned a SABR playback error ({kind}, code {code})");
                }
                45 | 46 => bail!(
                    "YouTube requested a new playback position or session during the SABR transfer"
                ),
                58 => {
                    let protection = Protection::decode(&*data)?;
                    match protection.status {
                        0 => (),
                        1 => self.pending_budget = None,
                        2 => {
                            let allowed = protection.max_retries.unwrap_or(1).min(2);
                            let budget = self.pending_budget.get_or_insert(allowed);
                            *budget = (*budget).min(allowed);
                        }
                        3 => bail!(VerificationRequired(
                            "YouTube rejected SABR stream verification (status 3)."
                        )),
                        _ => bail!("YouTube returned an unknown SABR verification status"),
                    }
                }
                _ => {}
            }
        }
        if let Some(remaining) = &mut self.pending_budget {
            if !next_request_offered || *remaining == 0 {
                bail!(VerificationRequired(
                    "SABR stream verification is still pending (status 2)."
                ));
            }
            *remaining -= 1;
        }
        ensure!(
            parts.is_empty(),
            "YouTube ended a SABR response inside a segment"
        );
        Ok(())
    }
}
pub fn download(
    http: &Http,
    offer: &Selection,
    video: &mut dyn Write,
    audio: &mut dyn Write,
    progress: &mut impl FnMut(u64),
) -> Result<()> {
    let mut session = Session {
        video_id: &offer.video_id,
        tracks: [
            Track::new(&offer.video, video),
            Track::new(&offer.audio, audio),
        ],
        cookie: None,
        redirect: None,
        backoff: 0,
        pending_budget: None,
    };
    let mut endpoint = offer.endpoint.clone();
    let mut idle = 0;
    for index in 0..100_000 {
        let marker = |s: &Session| {
            s.tracks
                .each_ref()
                .map(|t| (t.initialized, t.buffered.as_ref().map(|r| r.last)))
        };
        let before = marker(&session);
        let client = offer.web_version.as_ref().map(|v| Client {
            name: 1,
            version: v.clone(),
        });
        let request = Request {
            state: AbrState {
                resolution: offer.resolution,
                time: i64::try_from(session.tracks.iter().map(Track::end).min().unwrap_or(0))?,
                tracks: 0,
            },
            initialized: session
                .tracks
                .iter()
                .filter(|t| t.initialized)
                .map(|t| t.format.clone())
                .collect(),
            buffered: session
                .tracks
                .iter()
                .filter_map(|t| t.buffered.clone())
                .collect(),
            config: offer.config.clone(),
            video: offer.video.clone(),
            audio: offer.audio.clone(),
            context: Streamer {
                client,
                cookie: session.cookie.clone(),
            },
        };
        let mut url = endpoint.clone();
        url.query_pairs_mut().append_pair("rn", &index.to_string());
        let response = http.sabr(&url, request.encode_to_vec())?;
        session.consume(response, progress)?;
        if session.pending_budget.is_none() && session.tracks.iter().all(Track::complete) {
            return Ok(());
        }
        idle = if marker(&session) == before {
            idle + 1
        } else {
            0
        };
        ensure!(
            idle < 3,
            "YouTube sent no further SABR media for the selected tracks"
        );
        if let Some(url) = session.redirect.take() {
            endpoint = url
        }
        ensure!(
            session.backoff <= 30_000,
            "YouTube requested a longer SABR retry delay"
        );
        std::thread::sleep(Duration::from_millis(session.backoff.into()));
    }
    bail!("SABR transfer exceeded the request limit")
}

#[cfg(test)]
mod tests;
