// SPDX-License-Identifier: MPL-2.0
//! The four-byte frame header (crate header, frame map).

use crate::input::FrameHeader;

pub(crate) const HEADER_BYTES: usize = 4;
/// Layer II at 384 kbit/s and 32 kHz, with the padding slot.
pub(crate) const MAX_FRAME_BYTES: usize = 1729;

/// Sync, identifier, layer and sampling rate.
const KEY_MASK: u32 = 0xfffe_0c00;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Layer {
    One,
    Two,
}

impl Layer {
    /// Samples per channel in a frame.
    #[must_use]
    pub const fn samples(self) -> usize {
        match self {
            Self::One => 384,
            Self::Two => 1152,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Stereo,
    /// The sub-bands from `bound` up share their samples.
    Joint {
        bound: u8,
    },
    Dual,
    Single,
}

impl Mode {
    #[must_use]
    pub const fn channels(self) -> usize {
        match self {
            Self::Single => 1,
            _ => 2,
        }
    }
}

/// Pre-emphasis of the coded signal. The decoder does not undo it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Emphasis {
    None,
    /// 50 and 15 microseconds, as on audio discs.
    Disc,
    Reserved,
    /// CCITT J.17.
    J17,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools, reason = "the bits of the header")]
pub struct Header {
    pub layer: Layer,
    pub protected: bool,
    /// Bit rate of all channels in kbit/s.
    pub kbit: u16,
    pub sample_hz: u32,
    pub padding: bool,
    pub private: bool,
    pub mode: Mode,
    pub copyright: bool,
    pub original: bool,
    pub emphasis: Emphasis,
    word: u32,
}

/// Bit rates by index, layer I and layer II.
const KBIT: [[u16; 14]; 2] = [
    [
        32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
    ],
    [
        32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
    ],
];

impl Header {
    /// Decodes a header. `None` for no sync, a reserved value, and the
    /// formats this crate refuses (crate header, quirk 10).
    #[must_use]
    pub fn parse(word: u32) -> Option<Self> {
        let field = |low: u32, bits: u32| (word >> low) & ((1 << bits) - 1);
        let layer = match field(17, 15) {
            0x7fff => Layer::One,
            0x7ffe => Layer::Two,
            _ => return None,
        };
        let rates = KBIT[usize::from(layer == Layer::Two)];
        let index = field(12, 4).checked_sub(1)?;
        let kbit = *rates.get(index as usize)?;
        let sample_hz = match field(10, 2) {
            0 => 44_100,
            1 => 48_000,
            2 => 32_000,
            _ => return None,
        };
        let mode = match field(6, 2) {
            0 => Mode::Stereo,
            1 => Mode::Joint {
                bound: [4, 8, 12, 16][field(4, 2) as usize],
            },
            2 => Mode::Dual,
            _ => Mode::Single,
        };
        let emphasis = match field(0, 2) {
            0 => Emphasis::None,
            1 => Emphasis::Disc,
            2 => Emphasis::Reserved,
            _ => Emphasis::J17,
        };
        Some(Self {
            layer,
            protected: field(16, 1) == 0,
            kbit,
            sample_hz,
            padding: field(9, 1) != 0,
            private: field(8, 1) != 0,
            mode,
            copyright: field(3, 1) != 0,
            original: field(2, 1) != 0,
            emphasis,
            word,
        })
    }

    /// Bytes of the whole frame, header included.
    #[must_use]
    pub const fn frame_bytes(self) -> usize {
        let bits = self.kbit as u32 * 1000;
        let padding = self.padding as u32;
        let bytes = match self.layer {
            Layer::One => (12 * bits / self.sample_hz + padding) * 4,
            Layer::Two => 144 * bits / self.sample_hz + padding,
        };
        bytes as usize
    }

    /// The last two bytes, which the check code covers.
    pub(crate) const fn checked(self) -> [u8; 2] {
        let [_, _, third, fourth] = self.word.to_be_bytes();
        [third, fourth]
    }

    /// Whether `key` is one that [`FrameHeader::key`] can return.
    pub(crate) fn is_key(key: u32) -> bool {
        // Any bit rate index will do.
        key & !KEY_MASK == 0 && Self::parse(key | 0x1000).is_some()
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
        self.word & KEY_MASK
    }
}
