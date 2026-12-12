// SPDX-License-Identifier: MPL-2.0
//! Sequential Symphonia 0.6.1 decode into [`pcm-triangle-v1`](super::normalize).
//!
//! `AudioDecoderOptions::gapless` stays at its default `true`. The samples
//! returned by the decoder are `N`. This module does not trim them again.
//!
//! Compressed length is unknown until EOF, so each produced output is checked
//! against a caller-supplied running admission total. A failure drops the
//! buffer and publishes nothing. The source reports itself unseekable and of
//! unknown length: that skips the MP3 bitrate duration estimate and the
//! trailing ID3 probe. `ID3v2` prefixes are hashed and skipped; `id3v1`
//! and `id3v2` features stay off, and iTunSMPB is not a second trim.
//!
//! The hashing reader borrows the original descriptor. No reopen, unsafe
//! adapter or filesystem object reaches the core.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use symphonia::core::audio::{Audio, Channels, GenericAudioBufferRef};
use symphonia::core::codecs::audio::well_known::{
    CODEC_ID_FLAC, CODEC_ID_MP1, CODEC_ID_MP2, CODEC_ID_MP3,
};
use symphonia::core::codecs::audio::{AudioCodecId, AudioCodecParameters, AudioDecoderOptions};
use symphonia::core::common::Limit;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::default::{get_codecs, get_probe};

use super::error::{DiscError, ErrorKind};
use super::model::{AudioCounts, TrimRecord};
use super::normalize::{self, Normalizer, PAIRS_PER_SECTOR, PcmSink};
use super::source::HashingFile;

/// What the CUE declared, or what a WAVE member's magic selected.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Expect {
    Mp3,
    Flac,
    /// `fLaC` bytes declared as WAVE.
    WaveFlac,
}

/// One already-open member. Decode and encoded hash use this descriptor.
pub(crate) struct DecodeRequest<'a> {
    pub file: &'a mut File,
    pub path: &'a Path,
    /// Original length recorded by the importer before decoding.
    pub len: u64,
    pub expect: Expect,
    pub cancelled: &'a dyn Fn() -> bool,
    /// `pairs` is the normalized count produced so far. Fail closed on the cap.
    pub admit: &'a dyn Fn(u64) -> Result<(), DiscError>,
}

/// Sample counts and source hash. PCM was written to the caller's sector sink.
pub(crate) struct DecodedAudio {
    pub hash: [u8; 32],
    packet_bytes: u64,
    pub counts: AudioCounts,
    pub channels: u16,
    pub rate: u32,
    pub probed: String,
    pub frames: u32,
}

struct TrackInfo {
    id: u32,
    params: AudioCodecParameters,
    delay: Option<u32>,
    padding: Option<u32>,
    num_frames: Option<u64>,
    rate: u32,
    channels: u16,
}

/// Decode `request.file` once from offset 0. The decoder is dropped before return.
pub(crate) fn decode_member(
    request: DecodeRequest<'_>,
    sink: &mut impl PcmSink,
) -> Result<DecodedAudio, DiscError> {
    let DecodeRequest {
        file,
        path,
        len,
        expect,
        cancelled,
        admit,
    } = request;
    if !AudioDecoderOptions::default().gapless {
        return Err(corrupt(
            path,
            "AudioDecoderOptions::gapless default is not true",
        ));
    }
    declaration_gate(file, path, expect)?;
    let structure = if expect == Expect::Mp3 {
        Some(super::mpeg::inspect(file, path, cancelled)?)
    } else {
        None
    };
    let mut hashed = HashingFile::start(file, path, len, &[])?;
    let prefix = if let Some(structure) = &structure {
        hashed.skip(structure.start)?;
        None
    } else {
        Some(flac_prefix(&mut hashed, path, cancelled)?)
    };
    let audio_bytes = len - hashed.consumed();
    let read_limit = structure
        .as_ref()
        .map_or(audio_bytes, |structure| structure.end - structure.start);
    let source = Box::new(UnseekableFile::new(&mut hashed, prefix, read_limit));
    let stream = MediaSourceStream::new(source, MediaSourceStreamOptions::default());
    let mut hint = Hint::new();
    hint.with_extension(extension(expect));
    let mut format = get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default()
                .limit_tag_bytes(Limit::Maximum(0))
                .limit_visual_bytes(Limit::Maximum(0)),
        )
        .map_err(|error| map_symphonia(path, &error))?;
    let mut info = snapshot(path, format.as_ref(), expect)?;
    if let Some(structure) = &structure {
        let effective = u64::from(info.delay.unwrap_or(0)) + u64::from(info.padding.unwrap_or(0));
        if let Some((delay, padding)) = structure.trim {
            // With raw_padding < 529, Symphonia saturates effective padding to
            // zero; the raw total still differs, so reject this ambiguous trim.
            if info.delay.is_none()
                || info.padding.is_none()
                || effective != u64::from(delay) + u64::from(padding)
                || effective >= structure.samples
            {
                return Err(invalid_trim(path, &info, 0, 0, 0));
            }
        } else if effective != 0 {
            return Err(invalid_trim(path, &info, 0, 0, 0));
        } else {
            // Xing without a supported encoder trim may report Some(0).
            info.delay = None;
            info.padding = None;
        }
    }
    let mut decoded = decode_packets(path, expect, cancelled, admit, format.as_mut(), &info, sink)?;
    if structure.is_some_and(|structure| structure.samples != decoded.counts.decoded) {
        return Err(truncated(
            path,
            "decoded sample count differs from MPEG frame scan",
        ));
    }
    if expect != Expect::Mp3 && decoded.packet_bytes != audio_bytes {
        return Err(truncated(
            path,
            "FLAC packets do not cover the complete encoded audio",
        ));
    }
    drop(format);
    let hash = hashed.finish()?;
    if hash != hashed.replay()? {
        return Err(DiscError::new(
            ErrorKind::SourceChanged,
            format!("{}: member bytes changed during decode", path.display()),
        ));
    }
    decoded.hash = hash;
    Ok(decoded)
}

fn extension(expect: Expect) -> &'static str {
    match expect {
        Expect::Mp3 => "mp3",
        Expect::Flac | Expect::WaveFlac => "flac",
    }
}

fn declaration_gate(file: &mut File, path: &Path, expect: Expect) -> Result<(), DiscError> {
    file.seek(SeekFrom::Start(0))
        .map_err(|error| io_at(path, &error))?;
    let mut head = [0u8; 8192];
    let read = file.read(&mut head).map_err(|error| io_at(path, &error))?;
    file.seek(SeekFrom::Start(0))
        .map_err(|error| io_at(path, &error))?;
    let head = &head[..read];
    let flac = head.starts_with(b"fLaC");
    let wave = head.len() >= 12 && head.starts_with(b"RIFF") && &head[8..12] == b"WAVE";
    let mp3 = crate::classify::binary_conflict(head) == Some("MP3");
    match expect {
        Expect::Flac | Expect::WaveFlac if wave || mp3 => {
            Err(mismatch(path, "FLAC member probed as WAVE or MP3"))
        }
        Expect::Mp3 if flac || wave => Err(mismatch(path, "MP3 member probed as FLAC or WAVE")),
        Expect::Mp3 | Expect::Flac | Expect::WaveFlac => Ok(()),
    }
}

fn snapshot(
    path: &Path,
    format: &dyn FormatReader,
    expect: Expect,
) -> Result<TrackInfo, DiscError> {
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| corrupt(path, "container has no audio track"))?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .ok_or_else(|| corrupt(path, "audio track has no codec parameters"))?;
    check_codec(path, expect, params.codec)?;
    let rate = params
        .sample_rate
        .ok_or_else(|| corrupt(path, "audio track has no sample rate"))?;
    if !(8_000..=192_000).contains(&rate) {
        return Err(unsupported(
            path,
            &format!("sample rate {rate} Hz is outside 8000..=192000"),
        ));
    }
    let count = params.channels.as_ref().map_or(0, Channels::count);
    if count == 0 {
        return Err(corrupt(path, "audio track has no channels"));
    }
    if count > 2 {
        return Err(unsupported(path, "more than 2 channels"));
    }
    let channels = u16::try_from(count).map_err(|_error| unsupported(path, "channel count"))?;
    Ok(TrackInfo {
        id: track.id,
        params: params.clone(),
        delay: track.delay,
        padding: track.padding,
        num_frames: track.num_frames,
        rate,
        channels,
    })
}

fn check_codec(path: &Path, expect: Expect, codec: AudioCodecId) -> Result<(), DiscError> {
    match expect {
        Expect::Mp3 if codec == CODEC_ID_MP1 || codec == CODEC_ID_MP2 => {
            Err(unsupported(path, "MPEG audio layer I/II is unsupported"))
        }
        Expect::Mp3 if codec != CODEC_ID_MP3 => {
            Err(mismatch(path, "MP3 member probed as another codec"))
        }
        Expect::Flac | Expect::WaveFlac if codec != CODEC_ID_FLAC => {
            Err(mismatch(path, "FLAC member probed as another codec"))
        }
        Expect::Mp3 | Expect::Flac | Expect::WaveFlac => Ok(()),
    }
}

fn decode_packets(
    path: &Path,
    expect: Expect,
    cancelled: &dyn Fn() -> bool,
    admit: &dyn Fn(u64) -> Result<(), DiscError>,
    format: &mut dyn FormatReader,
    info: &TrackInfo,
    pcm: &mut impl PcmSink,
) -> Result<DecodedAudio, DiscError> {
    let mut options = AudioDecoderOptions::default();
    options.verify = expect != Expect::Mp3;
    let mut decoder = get_codecs()
        .make_audio_decoder(&info.params, &options)
        .map_err(|error| map_symphonia(path, &error))?;
    let mut normalizer = Normalizer::new(path, info.rate, info.channels)?;
    let mut leading = 0u64;
    let mut trailing = 0u64;
    let mut retained = 0u64;
    let mut packet_bytes = 0u64;
    loop {
        ensure_running(cancelled)?;
        let Some(packet) = format
            .next_packet()
            .map_err(|error| map_symphonia(path, &error))?
        else {
            break;
        };
        if packet.track_id != info.id {
            return Err(corrupt(path, "packet belongs to another track"));
        }
        packet_bytes = packet_bytes
            .checked_add(
                u64::try_from(packet.data.len()).map_err(|_| overflow(path, "packet bytes"))?,
            )
            .ok_or_else(|| overflow(path, "packet bytes"))?;
        let audio = decoder
            .decode(&packet)
            .map_err(|error| map_symphonia(path, &error))?;
        let output_frames =
            u64::try_from(audio.frames()).map_err(|_| overflow(path, "sample count"))?;
        let (remove_start, remove_end) = if expect == Expect::Mp3 {
            // A Layer III packet is one MPEG frame (1152 samples for MPEG-1,
            // 576 for MPEG-2/2.5). End-trim fields may exceed the packet's
            // actual length when padding spans packets; count removals, not
            // the unclamped request. This is accounting only: never trim PCM.
            let raw = if info.rate >= 32_000 { 1152 } else { 576 };
            let end = packet.trim_end.get().min(raw);
            let start = packet.trim_start.get().min(raw - end);
            if output_frames != raw - end - start {
                return Err(invalid_trim(path, info, start, end, output_frames));
            }
            (start, end)
        } else {
            (packet.trim_start.get(), packet.trim_end.get())
        };
        leading = leading
            .checked_add(remove_start)
            .ok_or_else(|| overflow(path, "trim"))?;
        trailing = trailing
            .checked_add(remove_end)
            .ok_or_else(|| overflow(path, "trim"))?;
        let next_retained = retained
            .checked_add(u64::try_from(audio.frames()).map_err(|_| overflow(path, "sample count"))?)
            .ok_or_else(|| overflow(path, "sample count"))?;
        // Admit the whole packet's exact normalized length before emitting it.
        admit(normalize::resampled_pairs(next_retained, info.rate)?)?;
        let frames = push_decoded(path, info, &audio, &mut normalizer, pcm)?;
        retained = retained
            .checked_add(frames)
            .ok_or_else(|| overflow(path, "sample count"))?;
        admit(normalizer.emitted())?;
    }
    let (trim, decoded_count) = classify_trim(path, expect, info, leading, trailing, retained)?;
    if retained == 0 {
        return Err(invalid(path, "decoded audio has no samples"));
    }
    let resampled = normalizer.finish(pcm)?;
    admit(resampled)?;
    if decoder.finalize().verify_ok == Some(false) {
        return Err(corrupt(
            path,
            "decoded audio verification checksum mismatch",
        ));
    }
    drop(decoder);
    let frames = normalize::file_frames(resampled)?;
    let padded = u64::from(frames)
        .checked_mul(PAIRS_PER_SECTOR)
        .and_then(|pairs| pairs.checked_sub(resampled))
        .ok_or_else(|| overflow(path, "padding"))?;
    Ok(DecodedAudio {
        hash: [0; 32],
        packet_bytes,
        counts: AudioCounts {
            decoded: decoded_count,
            leading_removed: leading,
            trailing_removed: trailing,
            retained,
            resampled,
            padded,
            trim,
        },
        channels: info.channels,
        rate: info.rate,
        probed: probed_label(expect, info, trim),
        frames,
    })
}

fn push_decoded(
    path: &Path,
    info: &TrackInfo,
    decoded: &GenericAudioBufferRef<'_>,
    normalizer: &mut Normalizer<'_>,
    pcm: &mut impl PcmSink,
) -> Result<u64, DiscError> {
    let rate = decoded.spec().rate();
    let channels = decoded.spec().channels().count();
    if rate != info.rate || channels != usize::from(info.channels) {
        return Err(corrupt(
            path,
            "sample rate or channel layout changed during decode",
        ));
    }
    let frames = decoded.frames();
    if frames == 0 {
        return Ok(0);
    }
    match decoded {
        GenericAudioBufferRef::S32(buffer) => push_signed(
            path,
            buffer.plane(0),
            buffer.plane(1),
            frames,
            info,
            normalizer,
            pcm,
        ),
        GenericAudioBufferRef::S16(buffer) => push_i16_planes(
            path,
            buffer.plane(0),
            buffer.plane(1),
            frames,
            info,
            normalizer,
            pcm,
        ),
        GenericAudioBufferRef::F32(buffer) => push_f32(
            path,
            buffer.plane(0),
            buffer.plane(1),
            frames,
            info,
            normalizer,
            pcm,
        ),
        GenericAudioBufferRef::F64(buffer) => push_f64(
            path,
            buffer.plane(0),
            buffer.plane(1),
            frames,
            info,
            normalizer,
            pcm,
        ),
        _ => Err(corrupt(path, "decoded sample format is unsupported")),
    }
}

fn push_signed(
    path: &Path,
    left: Option<&[i32]>,
    right: Option<&[i32]>,
    frames: usize,
    info: &TrackInfo,
    normalizer: &mut Normalizer<'_>,
    pcm: &mut impl PcmSink,
) -> Result<u64, DiscError> {
    let left = plane(path, left, frames)?;
    let right = optional_plane(path, right, frames, info.channels)?;
    for index in 0..frames {
        // Symphonia S32 samples are full-width, MSB-aligned Q31, including FLAC.
        let left_q = left[index];
        let right_q = right.map(|samples| samples[index]);
        normalizer.push_q31(left_q, right_q, pcm)?;
    }
    u64::try_from(frames).map_err(|_error| overflow(path, "frame count"))
}

fn push_i16_planes(
    path: &Path,
    left: Option<&[i16]>,
    right: Option<&[i16]>,
    frames: usize,
    info: &TrackInfo,
    normalizer: &mut Normalizer<'_>,
    pcm: &mut impl PcmSink,
) -> Result<u64, DiscError> {
    let left = plane(path, left, frames)?;
    let right = optional_plane(path, right, frames, info.channels)?;
    for index in 0..frames {
        let left_q = normalize::sign_extended_to_q31(path, i32::from(left[index]), 16)?;
        let right_q = right
            .map(|samples| normalize::sign_extended_to_q31(path, i32::from(samples[index]), 16))
            .transpose()?;
        normalizer.push_q31(left_q, right_q, pcm)?;
    }
    u64::try_from(frames).map_err(|_error| overflow(path, "frame count"))
}

fn push_f32(
    path: &Path,
    left: Option<&[f32]>,
    right: Option<&[f32]>,
    frames: usize,
    info: &TrackInfo,
    normalizer: &mut Normalizer<'_>,
    pcm: &mut impl PcmSink,
) -> Result<u64, DiscError> {
    let left = plane(path, left, frames)?;
    let right = optional_plane(path, right, frames, info.channels)?;
    for index in 0..frames {
        let left_q = normalize::ieee_to_q31(path, u64::from(left[index].to_bits()), 8, 23)?;
        let right_q = match right {
            Some(samples) => Some(normalize::ieee_to_q31(
                path,
                u64::from(samples[index].to_bits()),
                8,
                23,
            )?),
            None => None,
        };
        normalizer.push_q31(left_q, right_q, pcm)?;
    }
    u64::try_from(frames).map_err(|_error| overflow(path, "frame count"))
}

fn push_f64(
    path: &Path,
    left: Option<&[f64]>,
    right: Option<&[f64]>,
    frames: usize,
    info: &TrackInfo,
    normalizer: &mut Normalizer<'_>,
    pcm: &mut impl PcmSink,
) -> Result<u64, DiscError> {
    let left = plane(path, left, frames)?;
    let right = optional_plane(path, right, frames, info.channels)?;
    for index in 0..frames {
        let left_q = normalize::ieee_to_q31(path, left[index].to_bits(), 11, 52)?;
        let right_q = match right {
            Some(samples) => Some(normalize::ieee_to_q31(
                path,
                samples[index].to_bits(),
                11,
                52,
            )?),
            None => None,
        };
        normalizer.push_q31(left_q, right_q, pcm)?;
    }
    u64::try_from(frames).map_err(|_error| overflow(path, "frame count"))
}

fn plane<'a, T>(
    path: &Path,
    samples: Option<&'a [T]>,
    frames: usize,
) -> Result<&'a [T], DiscError> {
    let samples = samples.ok_or_else(|| corrupt(path, "decoded plane is missing"))?;
    if samples.len() < frames {
        return Err(corrupt(
            path,
            "decoded plane is shorter than its frame count",
        ));
    }
    Ok(samples)
}

fn optional_plane<'a, T>(
    path: &Path,
    samples: Option<&'a [T]>,
    frames: usize,
    channels: u16,
) -> Result<Option<&'a [T]>, DiscError> {
    if channels == 1 {
        return Ok(None);
    }
    plane(path, samples, frames).map(Some)
}

fn classify_trim(
    path: &Path,
    expect: Expect,
    info: &TrackInfo,
    leading: u64,
    trailing: u64,
    retained: u64,
) -> Result<(TrimRecord, u64), DiscError> {
    match expect {
        Expect::Flac | Expect::WaveFlac => classify_flac(path, info, leading, trailing, retained),
        Expect::Mp3 => classify_mp3(path, info, leading, trailing, retained),
    }
}

fn classify_flac(
    path: &Path,
    info: &TrackInfo,
    leading: u64,
    trailing: u64,
    retained: u64,
) -> Result<(TrimRecord, u64), DiscError> {
    if leading != 0 || trailing != 0 {
        return Err(corrupt(path, "FLAC packet reported an encoder trim"));
    }
    if let Some(declared) = info.num_frames
        && declared != retained
    {
        return Err(truncated(
            path,
            &format!("truncated audio at sample {retained}"),
        ));
    }
    Ok((TrimRecord::NotApplicable, retained))
}

fn classify_mp3(
    path: &Path,
    info: &TrackInfo,
    leading: u64,
    trailing: u64,
    retained: u64,
) -> Result<(TrimRecord, u64), DiscError> {
    match (info.delay, info.padding) {
        (None, None) => {
            if leading != 0 || trailing != 0 {
                return Err(invalid_trim(path, info, leading, trailing, retained));
            }
            Ok((TrimRecord::Untrimmed, retained))
        }
        (Some(delay), Some(padding)) => {
            let delay_ok = leading == u64::from(delay);
            let padding_ok = trailing == u64::from(padding);
            let frames_ok = info.num_frames.is_none_or(|frames| frames == retained);
            if !delay_ok || !padding_ok || !frames_ok {
                return Err(invalid_trim(path, info, leading, trailing, retained));
            }
            let decoded = retained
                .checked_add(leading)
                .and_then(|sum| sum.checked_add(trailing))
                .ok_or_else(|| overflow(path, "decoded count"))?;
            Ok((TrimRecord::Applied, decoded))
        }
        (Some(_), None) | (None, Some(_)) => {
            Err(invalid_trim(path, info, leading, trailing, retained))
        }
    }
}

fn probed_label(expect: Expect, info: &TrackInfo, trim: TrimRecord) -> String {
    match expect {
        Expect::Mp3 => format!(
            "MP3 {} Hz {} ch {}",
            info.rate,
            info.channels,
            trim.as_str()
        ),
        Expect::Flac | Expect::WaveFlac => format!("FLAC {} Hz {} ch", info.rate, info.channels),
    }
}

fn ensure_running(cancelled: &dyn Fn() -> bool) -> Result<(), DiscError> {
    if cancelled() {
        Err(DiscError::new(ErrorKind::Cancelled, "import cancelled"))
    } else {
        Ok(())
    }
}

fn map_symphonia(path: &Path, error: &SymError) -> DiscError {
    if let SymError::IoError(io_error) = error
        && let Some(disc_error) = io_error
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<DiscError>())
    {
        return disc_error.clone();
    }
    let kind = match error {
        SymError::IoError(io_error) if io_error.kind() == io::ErrorKind::UnexpectedEof => {
            ErrorKind::DecodeTruncated
        }
        SymError::IoError(_) => ErrorKind::Io,
        SymError::Unsupported(_) => ErrorKind::UnsupportedFormat,
        _ => ErrorKind::DecodeCorrupt,
    };
    DiscError::new(kind, format!("{}: {error}", path.display()))
}

/// Present only STREAMINFO to the decoder. Symphonia 0.6.1's native FLAC
/// reader retains pictures/application/cuesheet blocks despite `MetadataOptions`.
/// Hash and skip those original bytes with a fixed 8 KiB buffer instead.
fn flac_prefix(
    source: &mut HashingFile<'_>,
    path: &Path,
    cancelled: &dyn Fn() -> bool,
) -> Result<[u8; 42], DiscError> {
    if source.remaining() < 42 {
        return Err(truncated(path, "FLAC STREAMINFO is truncated"));
    }
    let mut prefix = [0; 42];
    source.read_exact(&mut prefix)?;
    if &prefix[..4] != b"fLaC" || prefix[4] & 127 != 0 || prefix[5..8] != [0, 0, 34] {
        return Err(corrupt(path, "FLAC must begin with a 34-byte STREAMINFO"));
    }
    let mut last = prefix[4] & 128 != 0;
    while !last {
        ensure_running(cancelled)?;
        if source.remaining() < 4 {
            return Err(truncated(path, "FLAC metadata header is truncated"));
        }
        let mut header = [0; 4];
        source.read_exact(&mut header)?;
        let kind = header[0] & 127;
        if kind == 0 || kind == 127 {
            return Err(corrupt(path, "invalid/repeated FLAC metadata block"));
        }
        last = header[0] & 128 != 0;
        let size = u64::from(u32::from_be_bytes([0, header[1], header[2], header[3]]));
        if size > source.remaining() {
            return Err(truncated(path, "FLAC metadata extends past EOF"));
        }
        source.skip(size)?;
    }
    prefix[4] = 128;
    Ok(prefix)
}

struct UnseekableFile<'a, 'b> {
    inner: &'a mut HashingFile<'b>,
    prefix: Option<[u8; 42]>,
    prefix_at: usize,
    remaining: u64,
}

impl<'a, 'b> UnseekableFile<'a, 'b> {
    fn new(file: &'a mut HashingFile<'b>, prefix: Option<[u8; 42]>, remaining: u64) -> Self {
        Self {
            inner: file,
            prefix,
            prefix_at: 0,
            remaining,
        }
    }
}

impl Read for UnseekableFile<'_, '_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(prefix) = self.prefix.as_ref() {
            let count = buf.len().min(prefix.len() - self.prefix_at);
            if count > 0 {
                buf[..count].copy_from_slice(&prefix[self.prefix_at..self.prefix_at + count]);
                self.prefix_at += count;
                return Ok(count);
            }
        }
        let take = buf
            .len()
            .min(usize::try_from(self.remaining).unwrap_or(usize::MAX));
        let read = self.inner.read(&mut buf[..take])?;
        self.remaining -= u64::try_from(read).map_err(io::Error::other)?;
        Ok(read)
    }
}

impl Seek for UnseekableFile<'_, '_> {
    fn seek(&mut self, _from: SeekFrom) -> io::Result<u64> {
        Err(io::Error::other("source does not support seeking"))
    }
}

impl MediaSource for UnseekableFile<'_, '_> {
    fn is_seekable(&self) -> bool {
        false
    }
    fn byte_len(&self) -> Option<u64> {
        None
    }
}

fn mismatch(path: &Path, detail: &str) -> DiscError {
    DiscError::new(
        ErrorKind::DeclarationMismatch,
        format!("{}: {detail}", path.display()),
    )
}

fn corrupt(path: &Path, detail: &str) -> DiscError {
    DiscError::new(
        ErrorKind::DecodeCorrupt,
        format!("{}: {detail}", path.display()),
    )
}

fn truncated(path: &Path, detail: &str) -> DiscError {
    DiscError::new(
        ErrorKind::DecodeTruncated,
        format!("{}: {detail}", path.display()),
    )
}

fn invalid(path: &Path, detail: &str) -> DiscError {
    DiscError::new(
        ErrorKind::InvalidSamples,
        format!("{}: {detail}", path.display()),
    )
}

fn unsupported(path: &Path, detail: &str) -> DiscError {
    DiscError::new(
        ErrorKind::UnsupportedFormat,
        format!("{}: {detail}", path.display()),
    )
}

fn invalid_trim(
    path: &Path,
    info: &TrackInfo,
    leading: u64,
    trailing: u64,
    retained: u64,
) -> DiscError {
    DiscError::new(
        ErrorKind::InvalidTrim,
        format!(
            "{}: invalid trim: delay {:?} padding {:?} removed {leading}/{trailing} retained {retained}",
            path.display(),
            info.delay,
            info.padding
        ),
    )
}

fn overflow(path: &Path, stage: &str) -> DiscError {
    DiscError::new(
        ErrorKind::ArithmeticOverflow,
        format!("{}: decode overflow during {stage}", path.display()),
    )
}

fn io_at(path: &Path, error: &io::Error) -> DiscError {
    DiscError::new(
        ErrorKind::Io,
        format!("{}: read member: {error}", path.display()),
    )
}

#[cfg(test)]
mod tests {
    use symphonia::core::codecs::audio::AudioDecoderOptions;

    use super::*;
    use std::cell::Cell;
    use std::io::Write;

    #[test]
    fn backend_io_preserves_disc_error() {
        let original = DiscError::new(ErrorKind::SourceChanged, "member shrank during import");
        let wrapped = SymError::IoError(io::Error::other(original.clone()));
        assert_eq!(map_symphonia(Path::new("changed"), &wrapped), original);
        assert_eq!(
            map_symphonia(
                Path::new("short"),
                &SymError::IoError(io::Error::from(io::ErrorKind::UnexpectedEof))
            )
            .kind(),
            ErrorKind::DecodeTruncated
        );
    }

    #[test]
    fn prepared_length_detects_shrink_before_decode() {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(b"fLaC").unwrap();
        let mut sink = Vec::new();
        let error = decode_member(
            DecodeRequest {
                file: &mut file,
                path: Path::new("shrunk.flac"),
                len: 42,
                expect: Expect::Flac,
                cancelled: &|| false,
                admit: &|_| Ok(()),
            },
            &mut sink,
        )
        .err()
        .unwrap();
        assert_eq!(error.kind(), ErrorKind::SourceChanged);
    }

    #[test]
    fn flac_metadata_loop_checks_cancellation() {
        let mut file = tempfile::tempfile().unwrap();
        let mut bytes = vec![0; 42];
        bytes[..8].copy_from_slice(b"fLaC\0\0\0\x22");
        bytes.extend_from_slice(&[1, 0, 0, 0, 1, 0, 0, 0, 0x81, 0, 0, 0]);
        file.write_all(&bytes).unwrap();
        let mut source = HashingFile::start(
            &mut file,
            Path::new("metadata.flac"),
            bytes.len() as u64,
            &[],
        )
        .unwrap();
        let calls = Cell::new(0);
        let cancelled = || {
            calls.set(calls.get() + 1);
            calls.get() == 2
        };
        let error = flac_prefix(&mut source, Path::new("metadata.flac"), &cancelled).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Cancelled);
        assert_eq!(source.consumed(), 46);
    }

    #[test]
    fn gapless_default_stays_on() {
        let options = AudioDecoderOptions::default();
        assert!(options.gapless);
        assert!(!options.verify);
    }
}
