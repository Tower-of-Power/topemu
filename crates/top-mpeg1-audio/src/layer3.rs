// SPDX-License-Identifier: MPL-2.0
//! Layer III, known as MP3, of ISO/IEC 11172-3 (MPEG-1) and ISO/IEC 13818-3 (MPEG-2, the
//! lower sampling rates).
//!
//! # Used in
//!
//! No machine yet. The Zeebo played such files through its operating environment.
//!
//! # Overview
//!
//! [`Layer3`] works like [`crate::Audio`]: [`Layer3::push`] buffers coded bytes,
//! [`Layer3::step`] gives at most one frame of 16-bit stereo samples, and the whole state
//! between two calls is a [`top_state::Pod`] value.
//!
//! # Frame map
//!
//! | Bytes | Field |
//! |---|---|
//! | 4 | header: as in layers I and II, with layer `01`; the bit before the layer is 0 for MPEG-2 |
//! | 2 | check code, if protected |
//! | 32, 17, 17, 9 | side information: MPEG-1 stereo and mono, MPEG-2 stereo and mono |
//! | | main data, of this frame and of later ones |
//!
//! | | MPEG-1 | MPEG-2 |
//! |---|---|---|
//! | Samples per channel | 1152, in two granules | 576, in one |
//! | Frame length | `floor(144 * rate / fs) + padding` | `floor(72 * rate / fs) + padding` |
//! | Main data starts back | up to 511 bytes | up to 255 |
//!
//! The main data of one granule and channel are scale factors, the lines coded in pairs (three
//! regions with a code table each), and lines of 0 and 1 coded in fours up to the end that the
//! side information gives. All further lines are zero.
//!
//! # Behaviour and quirks
//!
//! Everything below is normative unless it says "project contract".
//!
//! 1. **Steps.** Scale factors and lines from the bits (`side`, `spectrum`), both kinds of
//!    joint stereo (`stereo`), then per channel the order of short blocks, the alias
//!    butterflies, the inverse transform with windows and overlap, and the turned signs of odd
//!    rows of odd sub-bands (`hybrid`). The synthesis filter is that of the other layers.
//! 2. **First region of a switched block.** 36 lines, but 54 for the long shapes of MPEG-2. The
//!    second region is all the rest \[1] \[2].
//! 3. **Intensity stereo** covers the bands above the last one in which the right channel has a
//!    line that is not zero. Short blocks find that band for each window, and if any window
//!    has one, no long band of a mixed block is covered \[1]. The last band has no scale factor
//!    and takes that of the band before it.
//! 4. **Illegal intensity positions.** 7 and above in MPEG-1, and in MPEG-2 the largest value of
//!    a factor's width. Such a band is not intensity coded. Older decoders miss the second
//!    rule; \[1] and \[2] follow it.
//! 5. **A line that is not zero stays so** (project contract): it counts at least one step,
//!    because quirk 3 looks at it.
//! 6. **Block shapes in an order that the standard forbids** (project contract) get the window
//!    of each block as it is written. Decoders that merge the windows of two blocks give
//!    something else here.
//! 7. **Arithmetic** (project contract). Lines and sub-band samples have 26 fraction bits and are
//!    limited to ±4 after every stage. A line of value `n` and gain `g`, in quarters of a power
//!    of two, is `POWER[n] * 2^(g/4)`, with `POWER[n] = round(2^24 * n^(4/3))`. All other
//!    factors have 30 fraction bits. Every stage rounds once, to nearest, halves upwards.
//!    Saved states and output depend on these rules.
//! 8. **Accuracy.** Against the same steps in floating point the output is never off by more
//!    than 0.51 of a step of 16 bits, with a root mean square of 0.29. The standard's test
//!    asks for less than 0.29 with 16 fraction bits for full accuracy, and allows 16 times as
//!    much for limited accuracy.
//! 9. **Damaged frames** (project contract) are silence and keep the time, as in the other
//!    layers. Reasons are a wrong check code, main data that start before the stream does, a
//!    pair count above 288, a switched block of the normal shape, code tables 4 and 14, and
//!    pairs that run past their end. A group of four that does so is dropped alone.
//! 10. **Check code.** It covers the last two bytes of the header and the side information.
//! 11. **Refused** as a wrong header: free format, and the rates below 16 kHz, which are not
//!     part of either standard.
//! 12. The silent frame that encoders put first, with a table of contents inside, is decoded as
//!     any other. Trimming the delay of encoder and decoder is up to the caller.
//!
//! # Provenance
//!
//! The text of the standards is not public. The steps and tables were read in two decoders,
//! \[1] and \[2], and written here from the facts. `tools/mpeg_layer3_vectors.py` makes streams
//! that use every table and shape, and has a decoder of its own for them. That decoder was
//! compared with \[2], \[3] and an older release of \[1]: each stream without intensity
//! stereo agrees with \[3] to rounding, and each case of quirks 2 to 4 agrees with at least one.
//! No single decoder follows all of them, so the two MPEG-2 streams with intensity stereo agree
//! with none as a whole (U-5441).
//!
//! # References
//!
//! - \[1] `FFmpeg` at `b6699e4b484888dc1dee612d7ffe65f7900f05a0`,
//!   `libavcodec/mpegaudiodec_common.c:73` (code tables), `:362` (band widths),
//!   `libavcodec/mpegaudiodec_template.c:943` (stereo), `:1289` (side information).
//! - \[2] `minimp3` at `0dd168c43a4168a5954a8931d0c60f41ddf25322`, `minimp3.h:499` (side
//!   information), `:669` (scale factors), `:974` (stereo).
//! - \[3] `mpg123`, the installed program, as a reference for output.

mod codes;
mod hybrid;
mod side;
mod spectrum;
mod stereo;
mod tables;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod vectors;

use crate::Samples;
use crate::bits::Bits;
use crate::header::HEADER_BYTES;
use crate::input::{CODED_BYTES, FrameHeader, Input};
use crate::synthesis::Synthesis;
use side::{Block, Factors, Side};
use top_state::pod_struct;

/// The lines of one granule and channel, with [`FRACTION`] fraction bits.
type Lines = [i32; 576];
/// The sub-band samples of one granule and channel.
type Rows = [[i32; 32]; 18];

/// Fraction bits of lines and sub-band samples.
const FRACTION: i32 = 26;
/// The largest of them, which stands for 4.
const LIMIT: i32 = 1 << (FRACTION + 2);
/// Most bytes that main data can start before the frame.
const RESERVOIR: usize = 511;
/// 320 kbit/s at 32 kHz, with the padding byte.
const MAX_FRAME_BYTES: usize = 1441;

const _: () = assert!(MAX_FRAME_BYTES + HEADER_BYTES <= CODED_BYTES);

/// A product with a factor of 30 fraction bits, or a sum of such, as a line.
fn scaled(product: i64) -> i32 {
    limited((product + (1 << 29)) >> 30)
}

fn limited(value: i64) -> i32 {
    let limit = i64::from(LIMIT);
    i32::try_from(value.clamp(-limit, limit)).unwrap_or(0)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools, reason = "the bits of the header")]
pub struct Header {
    pub protected: bool,
    /// Bit rate of all channels in kbit/s.
    pub kbit: u16,
    pub sample_hz: u32,
    pub padding: bool,
    /// 1 or 2. A single channel is given out twice.
    pub channels: usize,
    /// The channels are coded as their sum and difference.
    pub mid_side: bool,
    /// The upper bands are coded once for both channels.
    pub intensity: bool,
    word: u32,
}

/// Bit rates by index, MPEG-1 and MPEG-2.
const KBIT: [[u16; 14]; 2] = [
    [
        32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ],
    [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
];

const SAMPLE_HZ: [u32; 6] = [44_100, 48_000, 32_000, 22_050, 24_000, 16_000];

impl Header {
    /// Decodes a header. `None` for no sync, another layer, a reserved value, and what this
    /// decoder refuses (quirk 11).
    #[must_use]
    pub fn parse(word: u32) -> Option<Self> {
        let field = |low: u32, bits: u32| (word >> low) & ((1 << bits) - 1);
        let low = match field(17, 15) {
            0x7ffd => false,
            0x7ff9 => true,
            _ => return None,
        };
        let kbit = *KBIT[usize::from(low)].get(field(12, 4).checked_sub(1)? as usize)?;
        let rate = field(10, 2) as usize;
        if rate == 3 {
            return None;
        }
        let joint = field(6, 2) == 1;
        Some(Self {
            protected: field(16, 1) == 0,
            kbit,
            sample_hz: SAMPLE_HZ[rate + if low { 3 } else { 0 }],
            padding: field(9, 1) != 0,
            channels: if field(6, 2) == 3 { 1 } else { 2 },
            mid_side: joint && field(5, 1) != 0,
            intensity: joint && field(4, 1) != 0,
            word,
        })
    }

    /// Whether this is one of the lower sampling rates of MPEG-2.
    const fn is_low(self) -> bool {
        self.sample_hz < 32_000
    }

    /// The place of the sampling rate in tables.
    fn rate(self) -> usize {
        let place = SAMPLE_HZ.iter().position(|&hz| hz == self.sample_hz);
        place.unwrap_or(0)
    }

    const fn granules(self) -> usize {
        if self.is_low() { 1 } else { 2 }
    }

    /// Samples per channel in a frame.
    #[must_use]
    pub const fn samples(self) -> usize {
        576 * self.granules()
    }

    /// Bytes of the whole frame, header included.
    #[must_use]
    pub const fn frame_bytes(self) -> usize {
        let bytes = 72_000 * self.granules() * self.kbit as usize / self.sample_hz as usize;
        bytes + self.padding as usize
    }

    /// The last two bytes, which the check code covers.
    const fn checked(self) -> [u8; 2] {
        let [_, _, third, fourth] = self.word.to_be_bytes();
        [third, fourth]
    }
}

impl FrameHeader for Header {
    fn from_word(word: u32) -> Option<Self> {
        Self::parse(word)
    }

    fn length(self) -> usize {
        self.frame_bytes()
    }

    fn key(self) -> u32 {
        // Sync, identifier, layer and sampling rate.
        self.word & 0xfffe_0c00
    }
}

/// A decoded frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameInfo {
    pub header: Header,
    /// Offset of the header from the start of the stream.
    pub stream_offset: u64,
    /// Pairs written to the caller's buffer.
    pub samples: usize,
    /// The frame was replaced by silence (quirk 9).
    pub damaged: bool,
}

/// Outcome of one [`Layer3::step`].
pub type Step = crate::Step<FrameInfo>;

/// The end of the main data seen so far.
#[derive(Clone, Copy)]
struct Reservoir {
    bytes: [u8; RESERVOIR],
    /// How many bytes at the end of the buffer are there.
    held: u32,
}

pod_struct!(Reservoir {
    1 => bytes: [u8; RESERVOIR],
    2 => held: u32,
});

impl Reservoir {
    const EMPTY: Self = Self {
        bytes: [0; RESERVOIR],
        held: 0,
    };

    /// The last `count` bytes, if there are so many.
    fn last(&self, count: usize) -> Option<&[u8]> {
        let held = (self.held as usize).min(RESERVOIR);
        (count <= held).then(|| &self.bytes[RESERVOIR - count..])
    }

    fn append(&mut self, data: &[u8]) {
        let data = &data[data.len().saturating_sub(RESERVOIR)..];
        let kept = RESERVOIR - data.len();
        self.bytes.copy_within(data.len().., 0);
        self.bytes[kept..].copy_from_slice(data);
        let held = (self.held as usize + data.len()).min(RESERVOIR);
        self.held = u32::try_from(held).unwrap_or(0);
    }
}

/// The lines of one granule for both channels, and the shape of each channel's block.
#[derive(Clone, Copy)]
struct Granule {
    lines: [Lines; 2],
    blocks: [Block; 2],
}

const SILENCE: Granule = Granule {
    lines: [[0; 576]; 2],
    blocks: [Block::NORMAL; 2],
};

/// The decoder of layer III and its whole state.
#[derive(Clone, Copy)]
pub struct Layer3 {
    input: Input,
    reservoir: Reservoir,
    /// What the last block of each channel adds to the next one.
    overlap: [[i32; 576]; 2],
    synthesis: Synthesis,
}

pod_struct!(Layer3 {
    1 => input: Input,
    2 => reservoir: Reservoir,
    3 => overlap: [[i32; 576]; 2],
    4 => synthesis: Synthesis,
});

impl Default for Layer3 {
    fn default() -> Self {
        Self::COLD
    }
}

impl Layer3 {
    /// Nothing buffered, silent filters.
    pub const COLD: Self = Self {
        input: Input::EMPTY,
        reservoir: Reservoir::EMPTY,
        overlap: [[0; 576]; 2],
        synthesis: Synthesis::SILENT,
    };

    /// Whether a restored value is one that this code can produce.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        // Any bit rate index will do for the key.
        let key = self.input.key;
        let key_header = Header::parse(key | 0x1000);
        self.input.fill as usize <= CODED_BYTES
            && (key == 0 || key_header.is_some_and(|header| header.key() == key))
            && self.reservoir.held as usize <= RESERVOIR
            && self
                .overlap
                .iter()
                .flatten()
                .all(|value| (-LIMIT..=LIMIT).contains(value))
            && self.synthesis.is_valid()
    }

    /// Buffers as much of `data` as fits and returns that length.
    pub fn push(&mut self, data: &[u8]) -> usize {
        self.input.push(data)
    }

    /// Buffered bytes that no step has consumed yet.
    #[must_use]
    pub fn buffered(&self) -> usize {
        self.input.buffered()
    }

    /// Decodes the next frame, if it is complete, into `out`.
    pub fn step(&mut self, out: &mut Samples) -> Step {
        let header: Header = match self.input.frame() {
            Ok(header) => header,
            Err(step) => return step,
        };
        let length = header.frame_bytes();
        let decoded = decode(header, self.input.body(length), &mut self.reservoir);
        let damaged = decoded.is_none();
        let mut granules = decoded.unwrap_or([SILENCE; 2]);
        let targets = out.chunks_exact_mut(576).take(header.granules());
        for (granule, target) in granules.iter_mut().zip(targets) {
            self.finish(header, granule, target);
        }
        let info = FrameInfo {
            header,
            stream_offset: self.input.offset,
            samples: header.samples(),
            damaged,
        };
        self.input.consume(length);
        Step::Frame(info)
    }

    /// From lines to samples.
    fn finish(&mut self, header: Header, granule: &mut Granule, out: &mut [[i16; 2]]) {
        let mut rows: [Rows; 2] = [[[0; 32]; 18]; 2];
        for (channel, rows) in rows.iter_mut().enumerate().take(header.channels) {
            hybrid::run(
                &mut granule.lines[channel],
                granule.blocks[channel],
                header.rate(),
                &mut self.overlap[channel],
                rows,
            );
        }
        if header.channels == 1 {
            rows[1] = rows[0];
        }
        let [left, right] = &rows;
        for ((left, right), target) in left.iter().zip(right).zip(out.chunks_exact_mut(32)) {
            self.synthesis.run([left, right], target);
        }
    }
}

/// Decodes a frame up to the lines, or `None` if it is damaged. The reservoir takes the main
/// data of the frame in any case.
fn decode(header: Header, body: &[u8], reservoir: &mut Reservoir) -> Option<[Granule; 2]> {
    let (code, body) = if header.protected {
        body.split_at_checked(2)?
    } else {
        (&[][..], body)
    };
    let (side_bytes, main) = body.split_at_checked(Side::bytes(header))?;
    let mut bits = Bits::new(side_bytes);
    let side = Side::read(&mut bits, header);
    let intact = !header.protected || bits.check_code(header.checked()).to_be_bytes() == *code;

    let mut data = [0; RESERVOIR + MAX_FRAME_BYTES];
    let before = side
        .as_ref()
        .and_then(|side| reservoir.last(side.begin))
        .map(|bytes| {
            data[..bytes.len()].copy_from_slice(bytes);
            bytes.len()
        });
    reservoir.append(main);
    let (side, before) = (side.filter(|_| intact)?, before?);
    let end = before + main.len();
    data[before..end].copy_from_slice(main);
    granules(header, &side, &mut Bits::new(&data[..end]))
}

fn granules(header: Header, side: &Side, bits: &mut Bits<'_>) -> Option<[Granule; 2]> {
    let mut decoded = [SILENCE; 2];
    let mut factors = [Factors::NONE; 2];
    for (index, granule) in decoded.iter_mut().enumerate().take(header.granules()) {
        for (channel, own) in factors.iter_mut().enumerate().take(header.channels) {
            let part = &side.parts[index][channel];
            let end = bits.position() + part.length;
            let shared = if index == 1 { side.shared[channel] } else { 0 };
            let intensity = header.intensity && channel == 1;
            own.read(bits, part, shared, header.is_low(), intensity);
            granule.lines[channel] = spectrum::read(bits, end, part, own, header.rate())?;
            granule.blocks[channel] = part.block;
            bits.seek(end);
        }
        if bits.overrun() {
            return None;
        }
        if header.mid_side || header.intensity {
            stereo::join(
                &mut granule.lines,
                header,
                &side.parts[index][1],
                &factors[1],
            );
        }
    }
    Some(decoded)
}
