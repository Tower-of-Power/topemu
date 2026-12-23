// SPDX-License-Identifier: MPL-2.0
//! Ogg Vorbis members under the `vorbis-granule-v1` length policy.
//!
//! # Used in
//!
//! CUE members declared `OGG`. Host import only, like the rest of `decode`.
//!
//! # Overview
//!
//! The pinned Symphonia Vorbis decoder turns packets into samples. This module
//! does everything around it: it reads Ogg pages itself, refuses any damage,
//! and decides from the page granule positions which samples are the track.
//! The backend's own Ogg reader is not used, because it resynchronizes over bad
//! pages and lost packets, which would silently shorten a track.
//!
//! # Behaviour and quirks
//!
//! ## Container subset
//!
//! One logical Vorbis stream, unchained and unmultiplexed, mono or stereo. Every
//! page must have a valid CRC, the next sequence number, the same serial number
//! and a continuation flag that agrees with the previous page \[1]. The three
//! header packets end before the first audio page \[2, A.2]. The file must end
//! with the page marked end-of-stream: anything after it is `UnsupportedFormat`,
//! and a file that stops before it is `DecodeTruncated`. The comment header is
//! hashed, never retained or interpreted. An empty audio packet is discarded
//! \[2, 4.3.1].
//!
//! ## Length policy `vorbis-granule-v1`
//!
//! A page's granule position is the end position, in samples per channel, of the
//! last packet that ends on it \[2, A.2]. The length of the track follows from
//! those positions alone. The decoder's surplus is dropped, whatever its size.
//!
//! 1. The first packet only primes the overlap and yields no samples.
//! 2. The first audio page fixes the start. If its position is smaller than the
//!    number of samples its packets yield, the difference is removed from the
//!    front. If it is larger, the stream starts late and nothing is removed.
//! 3. If the first audio page is also the last one, the start is position zero and
//!    the difference is removed from the end.
//! 4. Every later page must end exactly at its position, else `InvalidTrim`.
//! 5. The last page ends the track at its position. Surplus samples are removed.
//!    Missing samples are `DecodeTruncated`; a position before samples that
//!    earlier pages already delivered is `InvalidTrim`.
//!
//! An end-of-stream page on which no packet ends may carry the position -1
//! \[1, section 6]. It states nothing, and the last stated position ends the track.
//!
//! So `retained = final position - start position`, for any encoder.
//!
//! ## The same samples on every host
//!
//! The backend works in scalar `f32`. Rust does not fuse or reorder those
//! operations, so only calls into the host's maths library could differ:
//!
//! - The MDCT twiddle, FFT twiddle and window tables are `f64` sines and cosines rounded to `f32`.
//!   For all eight legal block sizes, no exact value lies closer than 17,000 `f64`
//!   units in the last place to a rounding boundary (computed with 200-bit
//!   arithmetic), so any usable library gives the same tables.
//! - Floor type 0 evaluates `f32` cosines and exponentials per packet. No such
//!   margin exists there, so it is `UnsupportedFormat`. Encoders have written
//!   floor type 1, an integer curve with a constant table, since before 1.0.
//! - The size of a type 1 codebook lookup is an integer root that the backend takes
//!   with `powf`. [`check_setup`] computes it with integers and refuses the stream
//!   if this host's `powf` disagrees.
//!
//! `pcm-triangle-v1` then works on the bits of each sample without floating point.
//! The authored test pins the PCM digest, so a host that differs fails that test.
//! It has been run on x86-64 Linux only.
//!
//! # Known unknowns
//!
//! None recorded.
//!
//! # References
//!
//! 1. RFC 3533, *The Ogg Encapsulation Format Version 0*, section 6 (page header,
//!    lacing, CRC): <https://www.rfc-editor.org/rfc/rfc3533.html>.
//! 2. Xiph.Org, *Vorbis I specification*: sections 3.2.1 and 9.2.3 (codebooks),
//!    4.2 (headers), 4.3.1 (packet type), 7.2.2 (floor 1), A.2 (granule position):
//!    <https://xiph.org/vorbis/doc/Vorbis_I_spec.html>.

use std::fs::File;
use std::path::Path;

use symphonia::core::audio::{Audio, GenericAudioBufferRef};
use symphonia::core::codecs::audio::well_known::CODEC_ID_VORBIS;
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia::core::io::{BitReaderRtl, ReadBitsRtl};
use symphonia::core::packet::Packet;
use symphonia::core::units::{Duration, Timestamp};
use symphonia::default::get_codecs;

use super::{
    DecodedAudio, corrupt, ensure_running, invalid, map_symphonia, mismatch, optional_plane,
    overflow, plane, sealed_hash, truncated, unsupported,
};
use crate::disc::error::{DiscError, ErrorKind};
use crate::disc::model::{AudioCounts, TrimRecord};
use crate::disc::normalize::{self, Normalizer, PAIRS_PER_SECTOR, PcmSink};
use crate::disc::source::HashingFile;

/// Largest header or audio packet kept in memory. Real ones stay under 64 KiB.
const MAX_PACKET: usize = 256 * 1024;
/// Packet type byte plus `vorbis`.
const HEADER_TAG: usize = 7;
const IDENT_LEN: usize = 30;

/// Decode one member from offset 0. `len` is the length recorded at open.
pub(super) fn decode_member(
    file: &mut File,
    path: &Path,
    len: u64,
    cancelled: &dyn Fn() -> bool,
    admit: &dyn Fn(u64) -> Result<(), DiscError>,
    sink: &mut impl PcmSink,
) -> Result<DecodedAudio, DiscError> {
    let mut source = HashingFile::start(file, path, len, &[])?;
    let mut pages = Pages::new(&mut source, path);
    let headers = Headers::read(&mut pages, cancelled)?;
    let mut track = Track::new(path, &headers, admit)?;
    while let Some(page) = pages.next()? {
        ensure_running(cancelled)?;
        track.page(&page, sink)?;
    }
    let mut decoded = track.finish(&headers, sink)?;
    decoded.hash = sealed_hash(&mut source, path)?;
    Ok(decoded)
}

/// The packets that end on one page.
struct Page {
    packets: Vec<Vec<u8>>,
    /// `None` is the encoded -1: no packet ends here.
    granule: Option<u64>,
    last: bool,
}

/// Strict reader of one Ogg logical stream.
struct Pages<'a, 'b> {
    source: &'a mut HashingFile<'b>,
    path: &'a Path,
    /// Serial and sequence number of the previous page.
    previous: Option<(u32, u32)>,
    /// Packet under assembly, and whether the last page left it open.
    packet: Vec<u8>,
    open: bool,
    /// Packets completed so far.
    count: u64,
    ended: bool,
}

impl<'a, 'b> Pages<'a, 'b> {
    fn new(source: &'a mut HashingFile<'b>, path: &'a Path) -> Self {
        Self {
            source,
            path,
            previous: None,
            packet: Vec::new(),
            open: false,
            count: 0,
            ended: false,
        }
    }

    fn next(&mut self) -> Result<Option<Page>, DiscError> {
        if self.ended {
            return Ok(None);
        }
        let mut header = [0u8; 27];
        self.fill(&mut header)?;
        if &header[..4] != b"OggS" {
            return Err(if self.previous.is_none() {
                mismatch(self.path, "OGG member is not an Ogg stream")
            } else {
                corrupt(self.path, "Ogg page does not follow the previous page")
            });
        }
        let flags = header[5];
        if header[4] != 0 || flags & !7 != 0 {
            return Err(corrupt(self.path, "unknown Ogg page version or flags"));
        }
        let mut lacing = vec![0u8; usize::from(header[26])];
        self.fill(&mut lacing)?;
        let mut body = vec![0u8; lacing.iter().map(|&size| usize::from(size)).sum()];
        self.fill(&mut body)?;
        let stored = little_u32(&header[22..26]);
        header[22..26].fill(0);
        if crc(crc(crc(0, &header), &lacing), &body) != stored {
            return Err(corrupt(self.path, "Ogg page checksum mismatch"));
        }
        self.order(
            flags,
            little_u32(&header[14..18]),
            little_u32(&header[18..22]),
        )?;

        let mut packets = Vec::new();
        let mut rest = body.as_slice();
        for &size in &lacing {
            let (part, next) = rest.split_at(usize::from(size));
            rest = next;
            self.append(part)?;
            self.open = size == 255;
            if !self.open {
                packets.push(std::mem::take(&mut self.packet));
                self.count += 1;
            }
        }
        let last = flags & 4 != 0;
        if last {
            if self.open {
                return Err(truncated(self.path, "the last Ogg packet is incomplete"));
            }
            if self.source.remaining() != 0 {
                return Err(unsupported(
                    self.path,
                    "data after the end of the Ogg stream (chained streams are unsupported)",
                ));
            }
            self.ended = true;
        }
        let granule = i64::from_le_bytes(
            header[6..14]
                .try_into()
                .map_err(|_| overflow(self.path, "Ogg granule position"))?,
        );
        let granule = match granule {
            -1 => None,
            value => Some(
                u64::try_from(value)
                    .map_err(|_| corrupt(self.path, "negative Ogg granule position"))?,
            ),
        };
        Ok(Some(Page {
            packets,
            granule,
            last,
        }))
    }

    /// Check the page against its predecessor.
    fn order(&mut self, flags: u8, serial: u32, sequence: u32) -> Result<(), DiscError> {
        let first = flags & 2 != 0;
        match self.previous {
            None if !first => {
                return Err(corrupt(self.path, "Ogg stream lacks its first page"));
            }
            Some((known, _)) if first || known != serial => {
                return Err(unsupported(
                    self.path,
                    "multiplexed Ogg streams are unsupported",
                ));
            }
            Some((_, previous)) if previous.wrapping_add(1) != sequence => {
                return Err(corrupt(self.path, "an Ogg page is missing or repeated"));
            }
            _ => {}
        }
        if (flags & 1 != 0) != self.open {
            return Err(corrupt(self.path, "Ogg packet continuation is broken"));
        }
        self.previous = Some((serial, sequence));
        Ok(())
    }

    fn append(&mut self, part: &[u8]) -> Result<(), DiscError> {
        // The comment header may carry artwork. Keep only its tag.
        let part = if self.count == 1 {
            &part[..part.len().min(HEADER_TAG - self.packet.len())]
        } else {
            part
        };
        if self.packet.len() + part.len() > MAX_PACKET {
            return Err(unsupported(self.path, "Vorbis packet exceeds 256 KiB"));
        }
        self.packet.extend_from_slice(part);
        Ok(())
    }

    fn fill(&mut self, buf: &mut [u8]) -> Result<(), DiscError> {
        let need = u64::try_from(buf.len()).map_err(|_| overflow(self.path, "Ogg page"))?;
        if need > self.source.remaining() {
            return Err(truncated(
                self.path,
                "the file ends before the last Ogg page",
            ));
        }
        self.source.read_exact(buf)
    }
}

/// Validated identification and setup headers.
struct Headers {
    /// Both packets back to back, as the backend expects them.
    extra: Vec<u8>,
    rate: u32,
    channels: u16,
}

impl Headers {
    fn read(pages: &mut Pages<'_, '_>, cancelled: &dyn Fn() -> bool) -> Result<Self, DiscError> {
        let path = pages.path;
        let mut packets = Vec::new();
        while packets.len() < 3 {
            ensure_running(cancelled)?;
            let page = pages
                .next()?
                .ok_or_else(|| truncated(path, "Vorbis headers are incomplete"))?;
            if packets.is_empty() {
                let ident = page.packets.first().map_or(&[][..], Vec::as_slice);
                if !is_header(ident, 1) {
                    return Err(mismatch(path, "Ogg stream does not hold Vorbis audio"));
                }
                if page.packets.len() != 1 || pages.open {
                    return Err(corrupt(path, "the first Ogg page is not a lone header"));
                }
            }
            packets.extend(page.packets);
        }
        let [ident, comment, setup] = packets.as_slice() else {
            return Err(corrupt(path, "audio shares a page with the Vorbis headers"));
        };
        if pages.open {
            return Err(corrupt(path, "audio shares a page with the Vorbis headers"));
        }
        if ident.len() != IDENT_LEN || !is_header(comment, 3) || !is_header(setup, 5) {
            return Err(corrupt(path, "malformed Vorbis headers"));
        }
        let channels = u16::from(ident[11]);
        let rate = little_u32(&ident[12..16]);
        if channels == 0 {
            return Err(corrupt(path, "audio track has no channels"));
        }
        if channels > 2 {
            return Err(unsupported(path, "more than 2 channels"));
        }
        if !(8_000..=192_000).contains(&rate) {
            return Err(unsupported(
                path,
                &format!("sample rate {rate} Hz is outside 8000..=192000"),
            ));
        }
        check_setup(path, &setup[HEADER_TAG..])?;
        Ok(Self {
            extra: [ident.as_slice(), setup.as_slice()].concat(),
            rate,
            channels,
        })
    }
}

fn is_header(packet: &[u8], kind: u8) -> bool {
    packet.first() == Some(&kind) && packet.get(1..HEADER_TAG) == Some(b"vorbis")
}

/// One track being decoded, positioned by granule.
struct Track<'a> {
    path: &'a Path,
    decoder: Box<dyn AudioDecoder>,
    normalizer: Normalizer<'a>,
    admit: &'a dyn Fn(u64) -> Result<(), DiscError>,
    rate: u32,
    channels: u16,
    /// Granule position of the next sample. `None` before the first audio page.
    position: Option<u64>,
    leading: u64,
    trailing: u64,
    retained: u64,
}

impl<'a> Track<'a> {
    fn new(
        path: &'a Path,
        headers: &Headers,
        admit: &'a dyn Fn(u64) -> Result<(), DiscError>,
    ) -> Result<Self, DiscError> {
        let mut params = AudioCodecParameters::new();
        params
            .for_codec(CODEC_ID_VORBIS)
            .with_sample_rate(headers.rate)
            .with_extra_data(headers.extra.clone().into_boxed_slice());
        // Packets carry no trim, so `gapless` only silences the priming packet.
        let decoder = get_codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default())
            .map_err(|error| map_symphonia(path, &error))?;
        Ok(Self {
            path,
            decoder,
            normalizer: Normalizer::new(path, headers.rate, headers.channels)?,
            admit,
            rate: headers.rate,
            channels: headers.channels,
            position: None,
            leading: 0,
            trailing: 0,
            retained: 0,
        })
    }

    fn page(&mut self, page: &Page, sink: &mut impl PcmSink) -> Result<(), DiscError> {
        if page.packets.is_empty() {
            // No packet ends here, so the position is normally -1 and states
            // nothing. An end marker that does restate it must agree.
            return match (page.granule, self.position) {
                (Some(granule), Some(position)) if page.last => self.check_end(granule, position),
                _ => Ok(()),
            };
        }
        let granule = page
            .granule
            .ok_or_else(|| corrupt(self.path, "Ogg audio page has no granule position"))?;
        let mut lead = 0;
        let mut position = match self.position {
            Some(position) => position,
            None if page.last => 0,
            None => {
                let available = self.measure(&page.packets)?;
                lead = available.saturating_sub(granule);
                granule.saturating_sub(available)
            }
        };
        for packet in page.packets.iter().filter(|packet| !packet.is_empty()) {
            let room = if page.last {
                granule
                    .checked_sub(position)
                    .ok_or_else(|| self.invalid_trim(granule, position))?
            } else {
                u64::MAX
            };
            let (skipped, kept) = self.packet(packet, lead, room, sink)?;
            lead -= skipped;
            position = position
                .checked_add(kept)
                .ok_or_else(|| overflow(self.path, "granule position"))?;
        }
        self.position = Some(position);
        if page.last {
            self.check_end(granule, position)
        } else if position == granule {
            Ok(())
        } else {
            Err(self.invalid_trim(granule, position))
        }
    }

    fn check_end(&self, granule: u64, position: u64) -> Result<(), DiscError> {
        match position.cmp(&granule) {
            std::cmp::Ordering::Less => Err(truncated(
                self.path,
                &format!("audio ends at sample {position} of {granule}"),
            )),
            std::cmp::Ordering::Equal => Ok(()),
            std::cmp::Ordering::Greater => Err(self.invalid_trim(granule, position)),
        }
    }

    /// Samples the first audio page yields. The decoder is rewound afterwards.
    fn measure(&mut self, packets: &[Vec<u8>]) -> Result<u64, DiscError> {
        let mut total = 0;
        for packet in packets.iter().filter(|packet| !packet.is_empty()) {
            let audio = decode(self.path, self.decoder.as_mut(), packet)?;
            total += u64::try_from(audio.frames()).map_err(|_| overflow(self.path, "samples"))?;
        }
        self.decoder.reset();
        Ok(total)
    }

    /// Decode one packet, dropping `lead` samples and keeping at most `room`.
    /// Returns the numbers dropped from the front and kept.
    fn packet(
        &mut self,
        packet: &[u8],
        lead: u64,
        room: u64,
        sink: &mut impl PcmSink,
    ) -> Result<(u64, u64), DiscError> {
        let path = self.path;
        let audio = decode(path, self.decoder.as_mut(), packet)?;
        let GenericAudioBufferRef::F32(buffer) = &audio else {
            return Err(corrupt(path, "decoded sample format is unsupported"));
        };
        let frames = buffer.frames();
        let total = u64::try_from(frames).map_err(|_| overflow(path, "samples"))?;
        let skipped = lead.min(total);
        let kept = room.min(total - skipped);
        self.leading += skipped;
        self.trailing += total - skipped - kept;
        if kept == 0 {
            return Ok((skipped, 0));
        }
        self.retained = self
            .retained
            .checked_add(kept)
            .ok_or_else(|| overflow(path, "samples"))?;
        (self.admit)(normalize::resampled_pairs(self.retained, self.rate)?)?;
        let left = plane(path, buffer.plane(0), frames)?;
        let right = optional_plane(path, buffer.plane(1), frames, self.channels)?;
        let start = usize::try_from(skipped).map_err(|_| overflow(path, "samples"))?;
        let end = start + usize::try_from(kept).map_err(|_| overflow(path, "samples"))?;
        for index in start..end {
            let q31 =
                |sample: f32| normalize::ieee_to_q31(path, u64::from(sample.to_bits()), 8, 23);
            let left = q31(left[index])?;
            let right = right.map(|samples| q31(samples[index])).transpose()?;
            self.normalizer.push_q31(left, right, sink)?;
        }
        Ok((skipped, kept))
    }

    fn finish(
        mut self,
        headers: &Headers,
        sink: &mut impl PcmSink,
    ) -> Result<DecodedAudio, DiscError> {
        if self.retained == 0 {
            return Err(invalid(self.path, "decoded audio has no samples"));
        }
        let resampled = self.normalizer.finish(sink)?;
        (self.admit)(resampled)?;
        let frames = normalize::file_frames(resampled)?;
        let padded = u64::from(frames)
            .checked_mul(PAIRS_PER_SECTOR)
            .and_then(|pairs| pairs.checked_sub(resampled))
            .ok_or_else(|| overflow(self.path, "padding"))?;
        Ok(DecodedAudio {
            hash: [0; 32],
            packet_bytes: 0,
            counts: AudioCounts {
                decoded: self.leading + self.retained + self.trailing,
                leading_removed: self.leading,
                trailing_removed: self.trailing,
                retained: self.retained,
                resampled,
                padded,
                trim: TrimRecord::Granule,
            },
            channels: headers.channels,
            rate: headers.rate,
            probed: format!("Ogg Vorbis {} Hz {} ch", headers.rate, headers.channels),
            frames,
        })
    }

    fn invalid_trim(&self, granule: u64, position: u64) -> DiscError {
        DiscError::new(
            ErrorKind::InvalidTrim,
            format!(
                "{}: Ogg granule position {granule} disagrees with sample {position}",
                self.path.display()
            ),
        )
    }
}

fn decode<'d>(
    path: &Path,
    decoder: &'d mut dyn AudioDecoder,
    packet: &[u8],
) -> Result<GenericAudioBufferRef<'d>, DiscError> {
    decoder
        .decode(&Packet::new(0, Timestamp::ZERO, Duration::ZERO, packet))
        .map_err(|error| map_symphonia(path, &error))
}

/// Refuse setups whose decode would depend on the host's maths library.
///
/// Walks the codebooks and floors, which precede every other part of the setup
/// header \[2, 4.2.4]. The backend validates the rest.
fn check_setup(path: &Path, body: &[u8]) -> Result<(), DiscError> {
    let mut setup = SetupBits {
        path,
        bits: BitReaderRtl::new(body),
    };
    for _ in 0..=setup.read(8)? {
        setup.codebook()?;
    }
    for _ in 0..=setup.read(6)? {
        setup.read(16)?; // Time domain transforms are placeholders.
    }
    for _ in 0..=setup.read(6)? {
        match setup.read(16)? {
            0 => return Err(unsupported(path, "Vorbis floor type 0 is unsupported")),
            1 => setup.floor()?,
            _ => return Err(corrupt(path, "unknown Vorbis floor type")),
        }
    }
    Ok(())
}

struct SetupBits<'a> {
    path: &'a Path,
    bits: BitReaderRtl<'a>,
}

impl SetupBits<'_> {
    fn read(&mut self, width: u32) -> Result<u32, DiscError> {
        self.bits
            .read_bits_leq32(width)
            .map_err(|_| corrupt(self.path, "Vorbis setup header is incomplete"))
    }

    fn codebook(&mut self) -> Result<(), DiscError> {
        if self.read(24)? != 0x56_4342 {
            return Err(corrupt(self.path, "Vorbis codebook marker is missing"));
        }
        let dimensions = self.read(16)?;
        let entries = self.read(24)?;
        // The backend's own ceilings; they also bound the loops below.
        if !(1..=32).contains(&dimensions) || !(1..=128 * 1024).contains(&entries) {
            return Err(unsupported(self.path, "Vorbis codebook size"));
        }
        if self.read(1)? == 1 {
            self.read(5)?;
            let mut assigned = 0;
            while assigned < entries {
                let left = entries - assigned;
                assigned += self.read(u32::BITS - left.leading_zeros())?;
            }
            if assigned > entries {
                return Err(corrupt(self.path, "Vorbis codebook has too many entries"));
            }
        } else {
            let sparse = self.read(1)? == 1;
            for _ in 0..entries {
                if !sparse || self.read(1)? == 1 {
                    self.read(5)?;
                }
            }
        }
        let values = match self.read(4)? {
            0 => return Ok(()),
            1 => {
                let exact = integer_root(entries, dimensions);
                if backend_root(entries, dimensions) != exact {
                    return Err(unsupported(
                        self.path,
                        "this host cannot size a Vorbis codebook exactly",
                    ));
                }
                exact
            }
            2 => entries * dimensions,
            _ => return Err(corrupt(self.path, "unknown Vorbis codebook lookup")),
        };
        self.read(32)?;
        self.read(32)?;
        let width = self.read(4)? + 1;
        self.read(1)?;
        for _ in 0..values {
            self.read(width)?;
        }
        Ok(())
    }

    fn floor(&mut self) -> Result<(), DiscError> {
        let partitions = self.read(5)?;
        let mut classes = Vec::new();
        for _ in 0..partitions {
            classes.push(self.read(4)?);
        }
        let mut dimensions = Vec::new();
        for _ in 0..classes.iter().max().map_or(0, |&highest| highest + 1) {
            dimensions.push(self.read(3)? + 1);
            let subclasses = self.read(2)?;
            if subclasses != 0 {
                self.read(8)?;
            }
            for _ in 0..1u32 << subclasses {
                self.read(8)?;
            }
        }
        self.read(2)?;
        let range = self.read(4)?;
        for class in classes {
            let class = usize::try_from(class).map_err(|_| overflow(self.path, "floor class"))?;
            for _ in 0..dimensions[class] {
                self.read(range)?;
            }
        }
        Ok(())
    }
}

/// Largest value whose `dimensions`-th power does not exceed `entries`.
fn integer_root(entries: u32, dimensions: u32) -> u32 {
    let fits = |value: u32| {
        value
            .checked_pow(dimensions)
            .is_some_and(|power| power <= entries)
    };
    let (mut low, mut high) = (0, entries.saturating_add(1));
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        if fits(middle) {
            low = middle;
        } else {
            high = middle;
        }
    }
    low
}

/// The same root the way the pinned backend takes it, on this host.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "both arguments are below 2^24 and the root is a small positive number"
)]
fn backend_root(entries: u32, dimensions: u32) -> u32 {
    (entries as f32).powf(1.0 / dimensions as f32).floor() as u32
}

fn little_u32(bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .rev()
        .fold(0, |value, &byte| (value << 8) | u32::from(byte))
}

/// Ogg page CRC: polynomial 0x04c11db7, most significant bit first, no inversion.
fn crc(seed: u32, bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0u32; 256];
        let mut index = 0;
        let mut top = 0u32;
        while index < 256 {
            let mut value = top << 24;
            let mut bit = 0;
            while bit < 8 {
                value = (value << 1) ^ (0x04c1_1db7 * (value >> 31));
                bit += 1;
            }
            table[index] = value;
            index += 1;
            top += 1;
        }
        table
    };
    bytes.iter().fold(seed, |value, &byte| {
        (value << 8) ^ TABLE[usize::from(value.to_be_bytes()[0] ^ byte)]
    })
}

#[cfg(test)]
mod tests {
    use super::{backend_root, crc, integer_root};

    #[test]
    fn page_checksum_matches_the_published_check_value() {
        // CRC-32 with this polynomial, zero seed and no inversion, of "123456789".
        assert_eq!(crc(0, b"123456789"), 0x89a1_897f);
    }

    #[test]
    fn codebook_roots_are_exact_and_agree_with_this_host() {
        for (entries, dimensions, root) in [
            (1, 1, 1),
            (15, 2, 3),
            (16, 2, 4),
            (81, 4, 3),
            (625, 4, 5),
            (6561, 8, 3),
            (6560, 8, 2),
            (131_072, 1, 131_072),
        ] {
            assert_eq!(integer_root(entries, dimensions), root);
            assert_eq!(backend_root(entries, dimensions), root);
        }
    }
}
