use anyhow::{Context, Result, ensure};
use oxideav_core::{Demuxer, MediaType, NullCodecResolver, Packet, StreamInfo, TimeBase};
use std::{
    fs::File,
    io::{BufReader, BufWriter, Read, Seek},
    path::Path,
};

pub fn signature(path: &Path) -> Result<[u8; 4]> {
    let mut magic = [0; 4];
    File::open(path)?.read_exact(&mut magic)?;
    Ok(magic)
}
fn open(path: &Path) -> Result<Box<dyn Demuxer>> {
    let mut input = BufReader::new(File::open(path)?);
    let mut magic = [0; 4];
    input.read_exact(&mut magic)?;
    input.rewind()?;
    if magic == [0x1a, 0x45, 0xdf, 0xa3] {
        Ok(oxideav_mkv::demux::open(
            Box::new(input),
            &NullCodecResolver,
        )?)
    } else {
        Ok(oxideav_mp4::demux::open(
            Box::new(input),
            &NullCodecResolver,
        )?)
    }
}
struct Track {
    reader: Box<dyn Demuxer>,
    info: StreamInfo,
    next: Option<Packet>,
    last_delta: Option<i64>,
}
impl Track {
    fn new(path: &Path, kind: MediaType) -> Result<Self> {
        let reader = open(path)?;
        let mut info = reader
            .streams()
            .iter()
            .find(|s| s.params.media_type == kind)
            .cloned()
            .context("Source lacks a required audio or video track")?;
        // Matroska stores an OpusHead v1, with little-endian multibyte fields.
        // The MP4 muxer expects the dOps v0 payload in network byte order.
        if info.params.codec_id.as_str() == "opus" && signature(path)? == [0x1a, 0x45, 0xdf, 0xa3] {
            let data = info
                .params
                .extradata
                .strip_prefix(b"OpusHead")
                .context("Missing WebM Opus header")?;
            ensure!(
                data.len() >= 11 && data[0] == 1,
                "Unsupported WebM Opus header"
            );
            let mut dops = data.to_vec();
            dops[0] = 0;
            dops[2..4].reverse(); // pre-skip
            dops[4..8].reverse(); // input sample rate
            dops[8..10].reverse(); // output gain
            info.params.extradata = dops;
        }
        let mut t = Self {
            reader,
            info,
            next: None,
            last_delta: None,
        };
        t.reader.set_active_streams(&[t.info.index]);
        t.advance()?;
        ensure!(t.next.is_some(), "Media track is empty");
        Ok(t)
    }
    fn advance(&mut self) -> Result<()> {
        self.next = loop {
            match self.reader.next_packet() {
                Ok(p) if p.stream_index == self.info.index && !p.data.is_empty() => break Some(p),
                Ok(_) => continue,
                Err(oxideav_core::Error::Eof) => break None,
                Err(e) => return Err(e.into()),
            }
        };
        Ok(())
    }
    // Round absolute boundaries before subtracting. Rounding each frame duration
    // in isolation would accumulate seconds of A/V drift on a long video.
    fn take_for_mp4(&mut self) -> Result<Packet> {
        let mut p = self.next.take().context("Missing media packet")?;
        self.advance()?;
        let rate = if self.info.params.media_type == MediaType::Audio {
            self.info.params.sample_rate.unwrap_or(1000)
        } else {
            1000
        };
        let scale = TimeBase::from_rate(rate);
        let convert = |t: i64| scale.ticks_of(p.time_base.seconds_of(t));
        let stamp = p.dts.or(p.pts).context("Missing media timestamp")?;
        let start = convert(stamp);
        let next_start = self.next.as_ref().and_then(|n| {
            n.dts
                .or(n.pts)
                .map(|t| scale.ticks_of(n.time_base.seconds_of(t)))
        });
        let delta = next_start
            .map(|s| s - start)
            .filter(|n| *n > 0)
            .or_else(|| {
                p.duration
                    .and_then(|d| stamp.checked_add(d))
                    .map(|t| convert(t) - start)
                    .filter(|n| *n > 0)
            })
            .or(self.last_delta)
            .context("Missing media packet duration")?;
        self.last_delta = Some(delta);
        p.pts = p.pts.map(convert);
        p.dts = p.dts.map(convert);
        p.duration = Some(delta);
        p.time_base = scale;
        Ok(p)
    }
    fn time(&self) -> f64 {
        self.next.as_ref().map_or(f64::INFINITY, |p| {
            p.time_base.seconds_of(p.dts.or(p.pts).unwrap_or(0))
        })
    }
}
pub fn merge(video: &Path, audio: &Path, out: &Path) -> Result<()> {
    let mut tracks = [
        Track::new(video, MediaType::Video)?,
        Track::new(audio, MediaType::Audio)?,
    ];
    let streams: Vec<_> = tracks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let mut s = t.info.clone();
            s.index = i as u32;
            s
        })
        .collect();
    let mut mux =
        oxideav_mp4::muxer::open(Box::new(BufWriter::new(File::create_new(out)?)), &streams)?;
    mux.write_header()?;
    while tracks.iter().any(|t| t.next.is_some()) {
        let i = usize::from(tracks[1].time() < tracks[0].time());
        let mut packet = tracks[i].take_for_mp4()?;
        packet.stream_index = i as u32;
        mux.write_packet(&packet)?;
    }
    mux.write_trailer()?;
    Ok(())
}
pub fn validate(path: &Path, duration: u64) -> Result<()> {
    let mut reader = open(path)?;
    let indexes: Vec<_> = [MediaType::Video, MediaType::Audio]
        .iter()
        .map(|kind| {
            reader
                .streams()
                .iter()
                .find(|s| s.params.media_type == *kind)
                .map(|s| s.index)
                .context("MP4 is missing a required track")
        })
        .collect::<Result<_>>()?;
    let mut spans = [(f64::INFINITY, f64::NEG_INFINITY); 2];
    loop {
        let p = match reader.next_packet() {
            Ok(p) => p,
            Err(oxideav_core::Error::Eof) => break,
            Err(e) => return Err(e.into()),
        };
        if let Some(i) = indexes.iter().position(|id| *id == p.stream_index) {
            ensure!(!p.data.is_empty(), "MP4 contains an empty packet");
            let start = p.pts.context("MP4 packet has no presentation time")?;
            spans[i].0 = spans[i].0.min(p.time_base.seconds_of(start));
            spans[i].1 = spans[i].1.max(
                p.time_base
                    .seconds_of(start.saturating_add(p.duration.unwrap_or(0))),
            );
        }
    }
    for (start, end) in spans {
        let len = end - start;
        ensure!(
            len.is_finite()
                && len > 0.0
                && (len - duration as f64).abs() <= (duration as f64 * 0.01).max(2.0),
            "MP4 track duration ({len:.2}s) differs from the source ({duration}s)"
        );
    }
    Ok(())
}

/// Convert each TS segment from Annex-B / ADTS to MP4 sample framing. The
/// generated playlist references only the staged file and preserves the real
/// segment boundaries so the parser reads one segment at a time.
pub fn normalize_transport_stream(path: &Path, segments: &[crate::hls::Segment]) -> Result<()> {
    use hls_transmux::{HlsInput, OutputFormat, TransmuxOptions, transmux_hls_to_mp4_async};
    use std::io::Write;
    let filename = path
        .file_name()
        .and_then(|s| s.to_str())
        .context("Missing track filename")?;
    let manifest = path.with_extension("m3u8");
    let mut writer = BufWriter::new(File::create_new(&manifest)?);
    let target = segments
        .iter()
        .map(|s| s.seconds.ceil() as u64)
        .max()
        .context("Empty HLS transfer")?;
    writeln!(
        writer,
        "#EXTM3U\n#EXT-X-VERSION:4\n#EXT-X-TARGETDURATION:{target}"
    )?;
    let mut offset = 0;
    for segment in segments {
        writeln!(
            writer,
            "#EXTINF:{},\n#EXT-X-BYTERANGE:{}@{}\n{}",
            segment.seconds, segment.bytes, offset, filename
        )?;
        offset += segment.bytes;
    }
    writeln!(writer, "#EXT-X-ENDLIST")?;
    writer.flush()?;
    let output = path.with_extension("normalized.mp4");
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(transmux_hls_to_mp4_async(
            HlsInput::Path(manifest),
            &output,
            TransmuxOptions {
                output_format: OutputFormat::FragmentedMp4,
                ..Default::default()
            },
        ))?;
    std::fs::rename(output, path)?;
    Ok(())
}

#[test]
fn transport_stream_and_separate_aac_make_valid_mp4() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures");
    let input = dir.path().join("video.part");
    std::fs::copy(fixtures.join("hls/video.mpegts"), &input)?;
    let segments = [9400, 9024, 9024].map(|bytes| crate::hls::Segment {
        bytes,
        seconds: 1.0,
    });
    normalize_transport_stream(&input, &segments)?;
    let output = dir.path().join("result.mp4");
    merge(&input, &fixtures.join("audio.m4a"), &output)?;
    validate(&output, 3)?;
    if let Some(path) = std::env::var_os("TUBEDRAWER_TS_TEST_OUTPUT") {
        let mut target = File::create_new(path)?;
        std::io::copy(&mut File::open(output)?, &mut target)?;
    }
    Ok(())
}
