// SPDX-License-Identifier: MPL-2.0
//! MPEG-1 audio decoder, layers I and II (ISO/IEC 11172-3).
//!
//! # Used in
//!
//! No machine yet. Consoles with an MPEG-1 decoder can share this crate next
//! to `top-mpeg1`, which holds the video and system parts. It knows the
//! coding standard only: host registers, buffer levels, presentation time,
//! attenuation and de-emphasis belong to the device that contains it.
//!
//! # Overview
//!
//! [`Audio::push`] buffers coded bytes and [`Audio::step`] turns them into at
//! most one frame of 16-bit stereo samples. The crate takes input in pieces
//! of any size, uses integers only, reads no clock, and gives the same output
//! on every host. Between two calls the whole state is in [`Audio`], which is
//! a [`top_state::Pod`] value.
//!
//! # Frame map
//!
//! | Bits | Field |
//! |---|---|
//! | 12 | sync, all ones |
//! | 1 | identifier, 1 for this standard |
//! | 2 | layer: `11` I, `10` II, `01` III |
//! | 1 | protection: 0 = a check code follows the header |
//! | 4 | bit rate index |
//! | 2 | sampling rate: 44 100, 48 000, 32 000 Hz |
//! | 1, 1 | padding slot, private |
//! | 2, 2 | mode: stereo, joint stereo, dual channel, single channel; mode extension |
//! | 1, 1, 2 | copyright, original, emphasis |
//! | 16 | check code, if protected |
//! | | allocation, selection (layer II), scale factors, samples, other data |
//!
//! | | Layer I | Layer II |
//! |---|---|---|
//! | Samples per channel | 384 | 1152 |
//! | Frame length | `floor(12 * rate / fs) + padding` slots of 4 bytes | `floor(144 * rate / fs) + padding` bytes |
//! | Scale factors per sub-band | 1 | 1 to 3, by the selection field |
//!
//! # Behaviour and quirks
//!
//! Everything below is normative unless it says "project contract", which
//! marks a choice that the standard leaves open.
//!
//! 1. **Allocation tables.** Layer II has four. At 56 to 80 kbit/s per
//!    channel, and at 48 kHz for every rate from 56 up, 27 sub-bands are
//!    coded; at 96 and more with the other sampling rates, 30. At 32 and 48
//!    kbit/s per channel there are 8, or 12 at 32 kHz. \[1] tables 13, 14 for
//!    48 kHz; \[2], \[3] for the others. A rate below 32 per channel, which
//!    the standard forbids in stereo, uses the low table (project contract).
//! 2. **Samples.** A code `c` with `L` levels stands for
//!    `(2c - (L - 1)) / L`, times the scale factor `2^(1 - i/3)`. This is the
//!    published `C * (s + D)` written out. With 3, 5 or 9 levels three
//!    samples share a code, the first in the lowest digit \[1] §7.2.1.5.
//! 3. **Joint stereo.** From the bound up, both channels share allocation and
//!    samples and keep their own scale factors \[1] §7.2.1.3.
//! 4. **Synthesis.** Each group of 32 sub-band samples passes the matrix
//!    `cos((16 + i)(2k + 1)pi / 64)` into a line of 1024 values and leaves it
//!    through a window of 512. The window is \[1] table C.1 times 32; every
//!    entry is a multiple of 2^-16.
//! 5. **Arithmetic** (project contract). The standard fixes accuracy, not
//!    arithmetic. With `CUBE[n] = round(2^26 * 2^(1 - n/3))`, `COS[m] =
//!    round(2^30 * cos(m * pi / 64))`, `D` the window times 2^16, and `rnd(a,
//!    b) = floor((2a + b) / 2b)`:
//!
//!    ```text
//!    S[k] = rnd((2c - (L - 1)) * CUBE[i mod 3], L * 2^(i div 3))
//!    V[i] = rnd(sum over k of COS[(16 + i)(2k + 1) mod 128] * S[k], 2^32)
//!    out  = rnd(sum over 16 of V * D, 2^25), clipped to 16 bits
//!    ```
//!
//!    No sum overflows 64 bits for any input. Against exact arithmetic the
//!    output differs by less than 0.51 of one step. Saved states and output
//!    depend on these formulas, so changing them is a behaviour change.
//! 6. **Synchronization** (project contract). While searching, a header is
//!    accepted if a second one with the same layer and sampling rate stands
//!    where the frame ends. After that each frame follows the one before, and
//!    a wrong header starts a new search. So the first frame is not decoded
//!    before the start of the second is there, and later ones as soon as they
//!    are complete.
//! 7. **Damaged frames** (project contract). If the check code is wrong, an
//!    allocation is the forbidden one, a shared code is out of range or the
//!    fields run past the frame, the frame counts as silence: the time is
//!    kept and the filter fades out. [`FrameInfo::damaged`] says so.
//! 8. **Check code.** CRC-16 with x^16 + x^15 + x^2 + 1 from all ones over the
//!    last two header bytes, the allocation and the selection fields \[1]
//!    §B.2. In layer I it covers the allocation \[3].
//! 9. **Scale factor index 63**, and a sample code of all ones in layer I, are
//!    forbidden. They continue the formula of quirk 2 (project contract).
//! 10. **Refused.** Layer III, the lower sampling rates of ISO/IEC 13818-3,
//!     and free format, whose header does not give the length. They count as
//!     a wrong header.
//! 11. **Single channel** output has the same sample in both places.
//!
//! # Provenance
//!
//! The coding of layer II, its tables for 48 kHz, the scale factors and the
//! window are from \[1], a public standard that repeats those parts. The text
//! of ISO/IEC 11172-3 is not public. What \[1] leaves out was read in two
//! decoders and written here from the facts: the two other allocation tables,
//! layer I, and the synthesis flow. `tools/mpeg1_audio_vectors.py` decodes
//! the test streams with a decoder of its own.
//!
//! # References
//!
//! - \[1] ETSI EN 300 401 V1.4.1 (2006-06), *Digital Audio Broadcasting (DAB)
//!   to mobile, portable and fixed receivers*, §7, annexes B and C.
//!   <https://www.etsi.org/deliver/etsi_en/300400_300499/300401/>
//! - \[2] `FFmpeg` at `b6699e4b484888dc1dee612d7ffe65f7900f05a0`,
//!   `libavcodec/mpegaudiodata.c:32` (table sizes and rows).
//! - \[3] The same, `libavcodec/mpegaudiodec_template.c:404` (layer I).
//! - \[4] `pl_mpeg` at `c871f2be022ece7ef4f64230b4fb8e1fb9eb6023`, the
//!   synthesis flow.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod bits;
mod frame;
mod header;
mod synthesis;
mod tables;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod vectors;

pub use header::{Emphasis, Header, Layer, Mode};

use header::{HEADER_BYTES, MAX_FRAME_BYTES};
use synthesis::Synthesis;
use top_state::pod_struct;

/// Most samples per channel in one frame.
pub const MAX_SAMPLES: usize = 1152;
/// Bytes the decoder can hold.
pub const CODED_BYTES: usize = 4096;

const _: () = assert!(MAX_FRAME_BYTES + HEADER_BYTES <= CODED_BYTES);

/// Samples of one frame, left then right.
pub type Samples = [[i16; 2]; MAX_SAMPLES];

/// A decoded frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameInfo {
    pub header: Header,
    /// Offset of the header from the start of the stream.
    pub stream_offset: u64,
    /// Pairs written to the caller's buffer.
    pub samples: usize,
    /// The frame was replaced by silence (quirk 7).
    pub damaged: bool,
}

/// Outcome of one [`Audio::step`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    /// No complete frame is buffered. Push more data.
    NeedInput,
    Frame(FrameInfo),
    /// Bytes that belong to no frame were passed over. One gap can be
    /// reported in several parts, which depend on how the input was split.
    Skipped {
        stream_offset: u64,
        bytes: usize,
    },
}

/// The decoder and its whole state.
#[derive(Clone, Copy)]
pub struct Audio {
    coded: [u8; CODED_BYTES],
    fill: u32,
    /// Offset of the first buffered byte from the start of the stream.
    offset: u64,
    /// [`Header::key`] of the stream being followed, or 0 while searching.
    key: u32,
    synthesis: Synthesis,
}

pod_struct!(Audio {
    1 => coded: [u8; CODED_BYTES],
    2 => fill: u32,
    3 => offset: u64,
    4 => key: u32,
    5 => synthesis: Synthesis,
});

impl Default for Audio {
    fn default() -> Self {
        Self::COLD
    }
}

impl Audio {
    /// Nothing buffered, silent filters.
    pub const COLD: Self = Self {
        coded: [0; CODED_BYTES],
        fill: 0,
        offset: 0,
        key: 0,
        synthesis: Synthesis::SILENT,
    };

    /// Whether a restored value is one that this code can produce.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.fill as usize <= CODED_BYTES
            && (self.key == 0 || Header::is_key(self.key))
            && self.synthesis.is_valid()
    }

    /// Buffers as much of `data` as fits and returns that length.
    pub fn push(&mut self, data: &[u8]) -> usize {
        let fill = self.buffered();
        let count = data.len().min(CODED_BYTES - fill);
        self.coded[fill..fill + count].copy_from_slice(&data[..count]);
        self.set_fill(fill + count);
        count
    }

    /// Buffered bytes that no step has consumed yet.
    #[must_use]
    pub fn buffered(&self) -> usize {
        (self.fill as usize).min(CODED_BYTES)
    }

    fn set_fill(&mut self, fill: usize) {
        self.fill = u32::try_from(fill).unwrap_or(0);
    }

    fn consume(&mut self, count: usize) {
        let fill = self.buffered();
        self.coded.copy_within(count..fill, 0);
        self.set_fill(fill - count);
        self.offset += count as u64;
    }

    /// The header at a buffered position, if the bytes there are one.
    fn header_at(&self, at: usize) -> Option<Header> {
        let bytes = self.coded[at..self.buffered()].first_chunk()?;
        Header::parse(u32::from_be_bytes(*bytes))
    }

    /// Decodes the next frame, if it is complete, into `out`.
    pub fn step(&mut self, out: &mut Samples) -> Step {
        let fill = self.buffered();
        if fill < HEADER_BYTES {
            return Step::NeedInput;
        }
        let Some(header) = self.header_at(0) else {
            return self.search();
        };
        let length = header.frame_bytes();
        if self.key != header.key() {
            self.key = 0;
            if fill < length + HEADER_BYTES {
                return Step::NeedInput;
            }
            if self.header_at(length).map(Header::key) != Some(header.key()) {
                return self.search();
            }
            self.key = header.key();
        }
        if fill < length {
            return Step::NeedInput;
        }
        let decoded = frame::decode(header, &self.coded[HEADER_BYTES..length]);
        let damaged = decoded.is_none();
        let bands = decoded.unwrap_or(frame::SILENCE);
        let samples = header.layer.samples();
        for (rows, target) in (0..samples / 32).zip(out.chunks_exact_mut(32)) {
            let [left, right] = [&bands[0][rows], &bands[1][rows]];
            self.synthesis.run([left, right], target);
        }
        let info = FrameInfo {
            header,
            stream_offset: self.offset,
            samples,
            damaged,
        };
        self.consume(length);
        Step::Frame(info)
    }

    /// Drops the first byte and all after it that cannot start a header.
    fn search(&mut self) -> Step {
        self.key = 0;
        let coded = &self.coded[..self.buffered()];
        let may_start = |at: usize| {
            coded[at] == 0xff && coded.get(at + 1).is_none_or(|next| next & 0xf0 == 0xf0)
        };
        let bytes = (1..coded.len())
            .find(|&at| may_start(at))
            .unwrap_or(coded.len());
        let stream_offset = self.offset;
        self.consume(bytes);
        Step::Skipped {
            stream_offset,
            bytes,
        }
    }
}
