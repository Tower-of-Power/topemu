// SPDX-License-Identifier: MPL-2.0
//! The Supercharger cassette signal (cartridge specification notes 12 and 13,
//! with the readings of note 19).
//!
//! The cartridge sees the tape through a sign comparator, so a tape here is a
//! run of comparator levels at a fixed sample rate, packed one bit per sample.
//! A synthesized `.a26` tape and a decoded `.wav` recording take the same
//! form. The tape is immutable media: the transport state that moves along it
//! lives in the cartridge latches.

use alloc::{boxed::Box, vec::Vec};
use core::fmt;

/// One load of a multi-load `.a26` image.
pub const BLOCK_LEN: usize = 8448;
/// Sample rate of a synthesized tape, as in the waveform of note 13.
pub const A26_SAMPLE_RATE: u32 = 44_100;
/// Most loads one image may carry. Real titles carry up to four.
pub const MAX_LOADS: usize = 32;

pub(super) const PAGE_LEN: usize = 256;
pub(super) const MAX_PAGES: usize = 24;
pub(super) const HEADER_AT: usize = 0x2000;
pub(super) const HEADER_LEN: usize = 8;
pub(super) const MAP_AT: usize = 0x2010;
pub(super) const SUM_AT: usize = 0x2040;
/// Sum modulo 256 of the header, and of each page's map byte, checksum byte
/// and payload.
pub(super) const CHECKSUM: u8 = 0x55;
/// Samples per bit: a zero is the shorter period (note 13).
const ZERO_SAMPLES: u32 = 10;
const ONE_SAMPLES: u32 = 15;
/// One second of silence ahead of each load.
const SILENCE_SAMPLES: u32 = A26_SAMPLE_RATE;
/// Alternating bit pairs of the lead-in and the footer.
const LEADER_PAIRS: u32 = 2755;
/// Largest `.wav` recording admitted, in samples (about 12 minutes at 48 kHz).
const MAX_WAV_SAMPLES: usize = 1 << 25;

/// Why a tape could not be built.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TapeError {
    /// An `.a26` image must be a whole number of 8,448-byte loads. A bare
    /// 6 KiB payload has no header and waits for U-1447.
    Length(usize),
    TooManyLoads(usize),
    /// The load's header page count or sum is wrong.
    Header {
        load: usize,
    },
    /// A page's map byte or sum is wrong.
    Page {
        load: usize,
        page: usize,
    },
    Wav(WavError),
}

/// Why a `.wav` recording is not a usable tape.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WavError {
    NotWave,
    Truncated,
    /// Only integer PCM (format 1) is read.
    Encoding(u16),
    /// Only one channel is read.
    Channels(u16),
    /// Only 8 and 16 bits per sample are read.
    Depth(u16),
    /// Rates outside 8 kHz to 192 kHz are refused.
    Rate(u32),
    Empty,
    TooLong,
}

impl fmt::Display for TapeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Length(len) => write!(
                f,
                "a Supercharger image is whole 8,448-byte loads, not {len} bytes"
            ),
            Self::TooManyLoads(count) => write!(f, "{count} loads exceed the {MAX_LOADS} allowed"),
            Self::Header { load } => write!(f, "load {load} has an invalid header"),
            Self::Page { load, page } => write!(f, "load {load} has an invalid page {page}"),
            Self::Wav(error) => write!(f, "unusable tape recording: {error:?}"),
        }
    }
}

impl core::error::Error for TapeError {}

/// Where a load starts on the tape and the ID its header carries.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Load {
    /// First sample of the load's silence.
    pub start: u64,
    pub id: u8,
}

/// Tape media as supplied by the host.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TapeMedia {
    /// One or more complete loads, synthesized into a waveform.
    A26(Box<[u8]>),
    /// A recorded waveform, opened only through the explicit tape path.
    Wav(Box<[u8]>),
}

impl TapeMedia {
    /// The supplied bytes, for the identity manifest.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        match self {
            Self::A26(bytes) | Self::Wav(bytes) => bytes,
        }
    }

    /// Tag that tells the media forms apart in the identity manifest.
    #[must_use]
    pub const fn kind(&self) -> u8 {
        match self {
            Self::A26(_) => 0,
            Self::Wav(_) => 1,
        }
    }

    /// Build the waveform.
    ///
    /// # Errors
    /// Refuses a malformed image or an unsupported recording.
    pub fn build(&self) -> Result<Tape, TapeError> {
        match self {
            Self::A26(bytes) => Tape::from_a26(bytes),
            Self::Wav(bytes) => Tape::from_wav(bytes),
        }
    }
}

/// The comparator levels of a cassette.
pub struct Tape {
    rate: u32,
    samples: u64,
    bits: Box<[u8]>,
    loads: Box<[Load]>,
    /// The `.a26` image the waveform was synthesized from, kept so that a fast
    /// load can read the loads without decoding the signal. A recording has
    /// none.
    image: Option<Box<[u8]>>,
}

#[derive(Default)]
struct Writer {
    bits: Vec<u8>,
    len: u64,
}

impl Writer {
    fn push(&mut self, level: bool) {
        if self.len % 8 == 0 {
            self.bits.push(0);
        }
        if level && let Some(last) = self.bits.last_mut() {
            *last |= 1u8 << (self.len & 7);
        }
        self.len += 1;
    }

    fn run(&mut self, level: bool, count: u32) {
        for _ in 0..count {
            self.push(level);
        }
    }

    /// One bipolar period, high half first.
    fn bit(&mut self, one: bool) {
        let period = if one { ONE_SAMPLES } else { ZERO_SAMPLES };
        self.run(true, period / 2);
        self.run(false, period - period / 2);
    }

    /// Most significant bit first.
    fn byte(&mut self, byte: u8) {
        for shift in (0..8).rev() {
            self.bit(byte >> shift & 1 != 0);
        }
    }

    fn leader(&mut self) {
        for _ in 0..LEADER_PAIRS {
            self.bit(false);
            self.bit(true);
        }
        self.bit(false);
        self.bit(false);
    }
}

pub(super) fn sum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |sum, &byte| sum.wrapping_add(byte))
}

impl Tape {
    /// Synthesize the tape of a multi-load `.a26` image, one load after the
    /// other in file order (note 13). Each load is one second of silence, the
    /// leader, the header, every page as map byte, checksum byte and payload,
    /// and the leader again as the footer. Published checksums are sent as
    /// they are.
    ///
    /// # Errors
    /// Refuses a length that is not whole loads, a header with a page count
    /// outside 1 to 24 or a sum other than `$55`, and a page with an invalid
    /// map byte or sum.
    pub fn from_a26(image: &[u8]) -> Result<Self, TapeError> {
        if image.is_empty() || image.len() % BLOCK_LEN != 0 {
            return Err(TapeError::Length(image.len()));
        }
        let count = image.len() / BLOCK_LEN;
        if count > MAX_LOADS {
            return Err(TapeError::TooManyLoads(count));
        }
        let mut out = Writer::default();
        let mut loads = Vec::with_capacity(count);
        for (load, block) in image.chunks_exact(BLOCK_LEN).enumerate() {
            let header = &block[HEADER_AT..HEADER_AT + HEADER_LEN];
            let pages = usize::from(header[3]);
            if pages == 0 || pages > MAX_PAGES || sum(header) != CHECKSUM {
                return Err(TapeError::Header { load });
            }
            for page in 0..pages {
                let map = block[MAP_AT + page];
                let checksum = block[SUM_AT + page];
                let payload = &block[page * PAGE_LEN..][..PAGE_LEN];
                // Bits 1-0 are the RAM bank 0 to 2, bits 4-2 the page.
                let ok = map & 0xe0 == 0
                    && map & 3 != 3
                    && sum(payload).wrapping_add(map).wrapping_add(checksum) == CHECKSUM;
                if !ok {
                    return Err(TapeError::Page { load, page });
                }
            }
            loads.push(Load {
                start: out.len,
                id: header[5],
            });
            out.run(false, SILENCE_SAMPLES);
            out.leader();
            for &byte in header {
                out.byte(byte);
            }
            for page in 0..pages {
                out.byte(block[MAP_AT + page]);
                out.byte(block[SUM_AT + page]);
                for &byte in &block[page * PAGE_LEN..][..PAGE_LEN] {
                    out.byte(byte);
                }
            }
            out.leader();
        }
        Ok(Self {
            rate: A26_SAMPLE_RATE,
            samples: out.len,
            bits: out.bits.into_boxed_slice(),
            loads: loads.into_boxed_slice(),
            image: Some(image.into()),
        })
    }

    /// Decode an integer PCM `.wav` recording through a sign comparator:
    /// a sample above zero (above 128 for 8-bit) is high. The recording is
    /// one load that starts at sample zero.
    ///
    /// # Errors
    /// Refuses anything but one-channel 8 or 16-bit PCM between 8 and 192 kHz,
    /// and an empty or over-long recording.
    pub fn from_wav(bytes: &[u8]) -> Result<Self, TapeError> {
        let wav = TapeError::Wav;
        if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
            return Err(wav(WavError::NotWave));
        }
        let mut format = None;
        let mut data = None;
        let mut at = 12;
        while at + 8 <= bytes.len() {
            let size = usize::try_from(u32::from_le_bytes([
                bytes[at + 4],
                bytes[at + 5],
                bytes[at + 6],
                bytes[at + 7],
            ]))
            .unwrap_or(usize::MAX);
            let body = at + 8;
            // A recorder that never finished its file leaves the data chunk
            // longer than the file: use what is there.
            let end = body.saturating_add(size).min(bytes.len());
            match &bytes[at..at + 4] {
                b"fmt " => {
                    if end - body < 16 || end - body != size {
                        return Err(wav(WavError::Truncated));
                    }
                    format = Some(&bytes[body..end]);
                }
                b"data" if data.is_none() => data = Some(&bytes[body..end]),
                _ => {}
            }
            at = body.saturating_add(size).saturating_add(size & 1);
        }
        let (Some(format), Some(data)) = (format, data) else {
            return Err(wav(WavError::Truncated));
        };
        let field = |at: usize| u16::from_le_bytes([format[at], format[at + 1]]);
        let rate = u32::from_le_bytes([format[4], format[5], format[6], format[7]]);
        match (field(0), field(2), field(14)) {
            (1, 1, 8 | 16) => {}
            (tag, _, _) if tag != 1 => return Err(wav(WavError::Encoding(tag))),
            (_, channels, _) if channels != 1 => return Err(wav(WavError::Channels(channels))),
            (_, _, depth) => return Err(wav(WavError::Depth(depth))),
        }
        if !(8_000..=192_000).contains(&rate) {
            return Err(wav(WavError::Rate(rate)));
        }
        let wide = field(14) == 16;
        let samples = data.len() / if wide { 2 } else { 1 };
        if samples == 0 {
            return Err(wav(WavError::Empty));
        }
        if samples > MAX_WAV_SAMPLES {
            return Err(wav(WavError::TooLong));
        }
        let mut out = Writer::default();
        for index in 0..samples {
            out.push(if wide {
                i16::from_le_bytes([data[2 * index], data[2 * index + 1]]) > 0
            } else {
                data[index] > 128
            });
        }
        Ok(Self {
            rate,
            samples: out.len,
            bits: out.bits.into_boxed_slice(),
            loads: Box::new([Load { start: 0, id: 0 }]),
            image: None,
        })
    }

    /// Samples per second.
    #[must_use]
    pub const fn rate(&self) -> u32 {
        self.rate
    }

    /// Length in samples.
    #[must_use]
    pub const fn len(&self) -> u64 {
        self.samples
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.samples == 0
    }

    #[must_use]
    pub fn loads(&self) -> &[Load] {
        &self.loads
    }

    /// The 8,448 bytes of load `index` as the image carried them, or `None`
    /// for a recording, which has no decoded loads, and for an index past the
    /// last load.
    #[must_use]
    pub fn block(&self, index: usize) -> Option<&[u8]> {
        self.image.as_deref()?.chunks_exact(BLOCK_LEN).nth(index)
    }

    /// The first sample of load `index`'s leader, the sample at which the
    /// loader can first lock on to it, or `None` past the last load.
    #[must_use]
    pub fn leader(&self, index: usize) -> Option<u64> {
        let load = self.loads.get(index)?;
        Some(load.start + u64::from(SILENCE_SAMPLES))
    }

    /// The sample at which load `index` ends and the next one's silence
    /// starts, or the end of the tape for the last load.
    #[must_use]
    pub fn load_end(&self, index: usize) -> Option<u64> {
        self.loads.get(index)?;
        Some(
            self.loads
                .get(index + 1)
                .map_or(self.samples, |next| next.start),
        )
    }

    /// Comparator level at `sample`. Past the end the tape is silent.
    #[must_use]
    pub fn level(&self, sample: u64) -> bool {
        if sample >= self.samples {
            return false;
        }
        usize::try_from(sample >> 3)
            .ok()
            .and_then(|index| self.bits.get(index))
            .is_some_and(|&bits| bits & (1u8 << (sample & 7)) != 0)
    }

    /// Sample reached `elapsed` ticks after `from`, at `ticks_per_second`.
    /// The count is exact for any split of the elapsed time because it is
    /// derived from the anchor, never accumulated. It stops at the end.
    #[must_use]
    pub fn advance(&self, from: u64, elapsed: u64, ticks_per_second: u64) -> u64 {
        if ticks_per_second == 0 {
            return from.min(self.samples);
        }
        let moved = u128::from(elapsed) * u128::from(self.rate) / u128::from(ticks_per_second);
        let at = u128::from(from) + moved;
        u64::try_from(at.min(u128::from(self.samples))).unwrap_or(self.samples)
    }
}

/// A key of the cassette deck. A cue stops the tape and puts it at the start
/// of the load at that position in file order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TapeKey {
    Play,
    Stop,
    /// Stop and return to the start of the tape.
    Rewind,
    Cue(u8),
}

impl TapeKey {
    /// First code of the deck keys in the console-switch byte of an input.
    const FIRST: u8 = 8;

    /// Code carried in the first data byte of an input event.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Play => Self::FIRST,
            Self::Stop => Self::FIRST + 1,
            Self::Rewind => Self::FIRST + 2,
            Self::Cue(_) => Self::FIRST + 3,
        }
    }

    /// Load position of a cue, zero for the other keys.
    #[must_use]
    pub const fn operand(self) -> u8 {
        match self {
            Self::Cue(load) => load,
            _ => 0,
        }
    }

    #[must_use]
    pub const fn from_code(code: u8, operand: u8) -> Option<Self> {
        match code {
            8 if operand == 0 => Some(Self::Play),
            9 if operand == 0 => Some(Self::Stop),
            10 if operand == 0 => Some(Self::Rewind),
            11 => Some(Self::Cue(operand)),
            _ => None,
        }
    }
}

/// The deck as seen at one instant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TapeStatus {
    pub loads: usize,
    /// Load the tape was last cued to.
    pub selected: usize,
    pub playing: bool,
    /// Sample under the head.
    pub position: u64,
    pub length: u64,
    pub rate: u32,
    /// Times the guest has entered the BIOS loader, wrapping. A change asks
    /// the host to offer the next load.
    pub cues: u16,
    /// Load ID the guest asked for when it last entered the loader.
    pub requested_id: u8,
}

/// A well-formed load for tests: `pages` pages bank 0, the payload of page
/// `n` filled with `fill + n`, header ID `id`.
#[doc(hidden)]
pub fn test_load(id: u8, pages: u8, fill: u8) -> Vec<u8> {
    let mut block = alloc::vec![0; BLOCK_LEN];
    for page in 0..usize::from(pages) {
        let payload = &mut block[page * PAGE_LEN..][..PAGE_LEN];
        payload.fill(fill.wrapping_add(u8::try_from(page).unwrap()));
        // Bank 0, page `page`.
        let map = u8::try_from(page).unwrap() << 2 & 0x1c;
        block[MAP_AT + page] = map;
        let total = sum(&block[page * PAGE_LEN..][..PAGE_LEN]).wrapping_add(map);
        block[SUM_AT + page] = CHECKSUM.wrapping_sub(total);
    }
    let header = &mut block[HEADER_AT..HEADER_AT + HEADER_LEN];
    header.copy_from_slice(&[0x00, 0xf6, 0x0b, pages, 0, id, 0x24, 0x02]);
    header[4] = CHECKSUM.wrapping_sub(sum(header));
    block
}

/// A one-page load for tests that carries its own code: the page of `code`
/// goes where `map` says, the header names `start` and `control`.
#[doc(hidden)]
pub fn test_program(id: u8, start: u16, control: u8, map: u8, code: &[u8]) -> Vec<u8> {
    let mut block = alloc::vec![0; BLOCK_LEN];
    block[..code.len()].copy_from_slice(code);
    block[MAP_AT] = map;
    let total = sum(&block[..PAGE_LEN]).wrapping_add(map);
    block[SUM_AT] = CHECKSUM.wrapping_sub(total);
    let [low, high] = start.to_le_bytes();
    let header = &mut block[HEADER_AT..HEADER_AT + HEADER_LEN];
    header.copy_from_slice(&[low, high, control, 1, 0, id, 0x24, 0x02]);
    header[4] = CHECKSUM.wrapping_sub(sum(header));
    block
}

#[cfg(test)]
mod tests {
    use super::test_load as block;
    use super::*;
    use alloc::vec;

    /// Samples of a bit pair stream: the number of whole bits and the level
    /// of the first sample of each.
    fn bits_of(tape: &Tape, from: u64, count: usize) -> Vec<bool> {
        let mut at = from;
        let mut out = Vec::new();
        for _ in 0..count {
            // A bit starts on a rising edge and ends before the next.
            let mut length = 1;
            assert!(tape.level(at));
            while tape.level(at + length) {
                length += 1;
            }
            while !tape.level(at + length) {
                length += 1;
            }
            out.push(length == u64::from(ONE_SAMPLES));
            at += length;
        }
        out
    }

    #[test]
    fn a26_stream_follows_the_waveform_of_note_13() {
        let tape = Tape::from_a26(&block(0, 2, 7)).unwrap();
        assert_eq!(tape.rate(), A26_SAMPLE_RATE);
        assert_eq!(tape.loads(), [Load { start: 0, id: 0 }]);
        // One second of silence, then the leader of alternating bits.
        for sample in [0, 1, 44_099] {
            assert!(!tape.level(sample));
        }
        let start = u64::from(SILENCE_SAMPLES);
        assert!(tape.level(start));
        assert_eq!(
            bits_of(&tape, start, 6),
            [false, true, false, true, false, true]
        );
        // Zero is ten samples, one is fifteen, each high first.
        assert!((0..5).all(|n| tape.level(start + n)));
        assert!((5..10).all(|n| !tape.level(start + n)));
        assert!(tape.level(start + 10));
        // Silence, two leaders, then 8 header bytes and two pages of 258
        // bytes. A leader is 2755 zero-one pairs and a terminating zero pair.
        let ones = bits_ones(&block(0, 2, 7));
        let data_bits = 8 * (8 + 2 * 258);
        let leader = u64::from(LEADER_PAIRS) * u64::from(ZERO_SAMPLES + ONE_SAMPLES)
            + 2 * u64::from(ZERO_SAMPLES);
        let data = ones * u64::from(ONE_SAMPLES) + (data_bits - ones) * u64::from(ZERO_SAMPLES);
        assert_eq!(tape.len(), u64::from(SILENCE_SAMPLES) + 2 * leader + data);
    }

    fn bits_ones(block: &[u8]) -> u64 {
        let mut ones = 0;
        let mut count = |byte: u8| ones += u64::from(byte.count_ones());
        block[HEADER_AT..HEADER_AT + HEADER_LEN]
            .iter()
            .for_each(|&b| count(b));
        for page in 0..2 {
            count(block[MAP_AT + page]);
            count(block[SUM_AT + page]);
            block[page * PAGE_LEN..][..PAGE_LEN]
                .iter()
                .for_each(|&b| count(b));
        }
        ones
    }

    #[test]
    fn loads_start_in_file_order_and_carry_their_ids() {
        let mut image = block(0, 1, 1);
        image.extend(block(4, 1, 2));
        image.extend(block(0, 3, 3));
        let tape = Tape::from_a26(&image).unwrap();
        let loads = tape.loads();
        assert_eq!(loads.len(), 3);
        assert_eq!(
            loads.iter().map(|load| load.id).collect::<Vec<_>>(),
            [0, 4, 0]
        );
        assert_eq!(loads[0].start, 0);
        assert!(loads[1].start > loads[0].start && loads[2].start > loads[1].start);
        // Each load starts with its own second of silence.
        assert!(!tape.level(loads[1].start + 100));
        assert!(tape.level(loads[1].start + u64::from(SILENCE_SAMPLES)));
    }

    #[test]
    fn malformed_images_are_refused_before_synthesis() {
        assert_eq!(Tape::from_a26(&[]).err(), Some(TapeError::Length(0)));
        assert_eq!(
            Tape::from_a26(&[0; 6144]).err(),
            Some(TapeError::Length(6144))
        );
        let good = block(0, 2, 5);
        let mut header = good.clone();
        header[HEADER_AT] ^= 1;
        assert_eq!(
            Tape::from_a26(&header).err(),
            Some(TapeError::Header { load: 0 })
        );
        let mut pages = good.clone();
        pages[HEADER_AT + 3] = 25;
        pages[HEADER_AT + 4] = pages[HEADER_AT + 4].wrapping_sub(23);
        assert_eq!(
            Tape::from_a26(&pages).err(),
            Some(TapeError::Header { load: 0 })
        );
        let mut payload = good.clone();
        payload[PAGE_LEN] ^= 1;
        assert_eq!(
            Tape::from_a26(&payload).err(),
            Some(TapeError::Page { load: 0, page: 1 })
        );
        // Bank 3 does not exist, even with a repaired sum.
        let mut map = good;
        map[MAP_AT] = 3;
        map[SUM_AT] = map[SUM_AT].wrapping_sub(3);
        assert_eq!(
            Tape::from_a26(&map).err(),
            Some(TapeError::Page { load: 0, page: 0 })
        );
    }

    #[test]
    fn position_is_exact_for_any_split_of_the_elapsed_time() {
        let tape = Tape::from_a26(&block(0, 1, 9)).unwrap();
        let tps = 161_079_525;
        assert_eq!(tape.advance(0, tps, tps), u64::from(A26_SAMPLE_RATE));
        // A position derived from one anchor is a pure function of the
        // elapsed ticks, so it never drifts with how a run is split.
        for elapsed in [1, 3652, 3653, 3654, 7_305, tps - 1, tps, tps + 1] {
            let direct = tape.advance(5, elapsed, tps);
            assert_eq!(
                u128::from(direct),
                (5 + u128::from(elapsed) * 44_100 / u128::from(tps)).min(u128::from(tape.len()))
            );
        }
        assert_eq!(tape.advance(7, u64::MAX, tps), tape.len());
        assert_eq!(tape.advance(7, 100, 0), 7);
    }

    fn wav(rate: u32, bits: u16, channels: u16, tag: u16, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + u32::try_from(data.len()).unwrap()).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * u32::from(bits / 8 * channels)).to_le_bytes());
        out.extend_from_slice(&(bits / 8 * channels).to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
        out.extend_from_slice(data);
        out
    }

    #[test]
    fn wav_goes_through_a_sign_comparator() {
        let pcm16 = [0x00, 0x00, 0x01, 0x00, 0xff, 0xff, 0x00, 0x80, 0xff, 0x7f];
        let tape = Tape::from_wav(&wav(22_050, 16, 1, 1, &pcm16)).unwrap();
        assert_eq!((tape.rate(), tape.len()), (22_050, 5));
        let levels: Vec<bool> = (0..6).map(|n| tape.level(n)).collect();
        assert_eq!(levels, [false, true, false, false, true, false]);
        assert_eq!(tape.loads(), [Load { start: 0, id: 0 }]);
        let tape = Tape::from_wav(&wav(8_000, 8, 1, 1, &[128, 129, 127, 255, 0])).unwrap();
        let levels: Vec<bool> = (0..5).map(|n| tape.level(n)).collect();
        assert_eq!(levels, [false, true, false, true, false]);
    }

    #[test]
    fn unsupported_recordings_are_refused() {
        let data = [0; 8];
        for (bytes, error) in [
            (wav(22_050, 16, 1, 3, &data), WavError::Encoding(3)),
            (wav(22_050, 16, 2, 1, &data), WavError::Channels(2)),
            (wav(22_050, 24, 1, 1, &data), WavError::Depth(24)),
            (wav(4_000, 16, 1, 1, &data), WavError::Rate(4_000)),
            (wav(22_050, 16, 1, 1, &[]), WavError::Empty),
            (vec![0; 64], WavError::NotWave),
            (b"RIFF\0\0\0\0WAVE".to_vec(), WavError::Truncated),
        ] {
            assert_eq!(Tape::from_wav(&bytes).err(), Some(TapeError::Wav(error)));
        }
    }

    #[test]
    fn deck_keys_round_trip_through_their_codes() {
        for key in [
            TapeKey::Play,
            TapeKey::Stop,
            TapeKey::Rewind,
            TapeKey::Cue(0),
            TapeKey::Cue(31),
        ] {
            assert_eq!(TapeKey::from_code(key.code(), key.operand()), Some(key));
        }
        assert_eq!(TapeKey::from_code(8, 1), None);
        assert_eq!(TapeKey::from_code(12, 0), None);
    }
}
