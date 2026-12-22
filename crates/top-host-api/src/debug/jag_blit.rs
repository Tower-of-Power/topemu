// SPDX-License-Identifier: MPL-2.0
//! The Atari Jaguar blitter log's data (F-JAG-DBG2b).
//!
//! # Overview
//!
//! Part of the same opt-in record as the video viewers, so
//! [`super::Probe::set_jag_video`] turns it on. One entry is one launched
//! command: its programmed registers, the colour bytes it actually wrote and
//! what it cost. Entries are kept per video field and are host-only, never
//! serialized. Register layout and command bits follow the blitter contract
//! in `top-tom`.

use alloc::{sync::Arc, vec::Vec};

/// Programmed longwords, `$F02200` to `$F0227B`.
pub const JAG_BLIT_REGISTERS: usize = 31;

/// Register names by longword offset. A 64-bit register takes two, low half
/// first.
pub const JAG_BLIT_REGISTER_NAMES: [&str; JAG_BLIT_REGISTERS] = [
    "A1_BASE",
    "A1_FLAGS",
    "A1_CLIP",
    "A1_PIXEL",
    "A1_STEP",
    "A1_FSTEP",
    "A1_FPIXEL",
    "A1_INC",
    "A1_FINC",
    "A2_BASE",
    "A2_FLAGS",
    "A2_MASK",
    "A2_PIXEL",
    "A2_STEP",
    "B_CMD",
    "B_COUNT",
    "B_SRCD.lo",
    "B_SRCD.hi",
    "B_DSTD.lo",
    "B_DSTD.hi",
    "B_DSTZ.lo",
    "B_DSTZ.hi",
    "B_SRCZ1.lo",
    "B_SRCZ1.hi",
    "B_SRCZ2.lo",
    "B_SRCZ2.hi",
    "B_PATD.lo",
    "B_PATD.hi",
    "B_IINC",
    "B_ZINC",
    "B_STOP",
];

/// `B_CMD` bits by name, from bit 0.
const COMMAND_BITS: [&str; 31] = [
    "SRCEN", "SRCENZ", "SRCENX", "DSTEN", "DSTENZ", "DSTWRZ", "CLIP_A1", "NOGO", "UPDA1F", "UPDA1",
    "UPDA2", "DSTA2", "GOURD", "GOURZ", "TOPBEN", "TOPNEN", "PATDSEL", "ADDDSEL", "ZMODE0",
    "ZMODE1", "ZMODE2", "LFU0", "LFU1", "LFU2", "LFU3", "CMPDST", "BCOMPEN", "DCOMPEN", "BKGWREN",
    "BUSHI", "SRCSHADE",
];

/// How a logged command ended.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum JagBlitEnd {
    /// Still running, or held at a collision stop, at the cut.
    #[default]
    Running,
    Finished,
    /// A `B_STOP` ABORT discarded the rest.
    Aborted,
}

/// One address generator's window, decoded from its registers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct JagBlitWindow {
    /// 1 or 2.
    pub generator: u8,
    pub base: u32,
    pub x: u16,
    pub y: u16,
    pub bits_per_pixel: u32,
    /// Window width in pixels.
    pub width: u32,
    /// X step code: 0 phrase, 1 pixel, 2 hold, 3 increment.
    pub x_add: u8,
}

/// One blitter command.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct JagBlit {
    /// Reference tick of the launch.
    pub at: u64,
    /// Beam at the launch.
    pub vc: u16,
    pub hc: u16,
    /// Programmed registers at the launch.
    pub registers: [u32; JAG_BLIT_REGISTERS],
    pub end: JagBlitEnd,
    /// System ticks from the launch to the end, or to the cut, with bus
    /// waits.
    pub ticks: u64,
    /// Bus transfers retired.
    pub reads: u32,
    pub writes: u32,
    /// Byte ranges of the colour writes, as address and length. Adjacent
    /// writes are joined.
    pub spans: Vec<(u32, u32)>,
    /// The record's bound dropped later ranges.
    pub spans_cut: bool,
}

impl JagBlit {
    #[must_use]
    pub const fn command(&self) -> u32 {
        self.registers[14]
    }

    /// Outer and inner counts as programmed. Zero encodes 65536 outer lines.
    #[must_use]
    pub const fn count(&self) -> (u16, u16) {
        let [a, b, c, d] = self.registers[15].to_be_bytes();
        (u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]))
    }

    /// Names of the set command bits.
    pub fn command_bits(&self) -> impl Iterator<Item = &'static str> {
        let command = self.command();
        (0..)
            .zip(COMMAND_BITS)
            .filter(move |&(bit, _)| command >> bit & 1 != 0)
            .map(|(_, name)| name)
    }

    #[must_use]
    pub const fn gouraud(&self) -> bool {
        self.command() & 1 << 12 != 0
    }

    /// Reads, compares, writes or interpolates depth.
    #[must_use]
    pub const fn depth(&self) -> bool {
        self.command() & (1 << 1 | 1 << 4 | 1 << 5 | 1 << 13 | 7 << 18) != 0
    }

    #[must_use]
    pub fn source(&self) -> JagBlitWindow {
        self.window(if self.command() & 1 << 11 != 0 { 1 } else { 2 })
    }

    #[must_use]
    pub fn destination(&self) -> JagBlitWindow {
        self.window(if self.command() & 1 << 11 != 0 { 2 } else { 1 })
    }

    fn window(&self, generator: u8) -> JagBlitWindow {
        let (base, flags, pixel) = if generator == 1 {
            (0, 1, 3)
        } else {
            (9, 10, 12)
        };
        let flags = self.registers[flags];
        let [a, b, c, d] = self.registers[pixel].to_be_bytes();
        JagBlitWindow {
            generator,
            base: self.registers[base] & 0x00ff_fff8,
            x: u16::from_be_bytes([c, d]),
            y: u16::from_be_bytes([a, b]),
            bits_per_pixel: 1 << (flags >> 3 & 7),
            width: ((4 + (flags >> 9 & 3)) << (flags >> 11 & 15)) / 4,
            x_add: (flags >> 16 & 3) as u8,
        }
    }

    /// Whether a colour write covered the byte at `address`.
    #[must_use]
    pub fn wrote(&self, address: u32) -> bool {
        self.spans
            .iter()
            .any(|&(start, len)| address.wrapping_sub(start) < len)
    }
}

/// The commands launched in one video field.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct JagBlitFrame {
    /// Oldest first.
    pub blits: Vec<Arc<JagBlit>>,
    /// Commands past the record's bound.
    pub omitted: u32,
    /// The record covers the field from its start.
    pub whole: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dsta2_swaps_the_windows() {
        let mut blit = JagBlit::default();
        blit.registers[0] = 0x1000;
        // 16 bpp, width 320, phrase mode.
        blit.registers[1] = 4 << 3 | 1 << 9 | 8 << 11;
        blit.registers[3] = 2 << 16 | 5;
        blit.registers[9] = 0x2000;
        blit.registers[14] = 1 << 11 | 1 << 12;
        assert_eq!(blit.source().base, 0x1000);
        assert_eq!(blit.destination().base, 0x2000);
        let source = blit.source();
        assert_eq!((source.bits_per_pixel, source.width), (16, 320));
        assert_eq!((source.x, source.y), (5, 2));
        assert_eq!(blit.command_bits().collect::<Vec<_>>(), ["DSTA2", "GOURD"]);
        assert!(blit.gouraud() && !blit.depth());
    }

    #[test]
    fn a_span_covers_its_bytes_only() {
        let blit = JagBlit {
            spans: alloc::vec![(0x100, 8)],
            ..JagBlit::default()
        };
        assert!(blit.wrote(0x100) && blit.wrote(0x107));
        assert!(!blit.wrote(0xff) && !blit.wrote(0x108));
    }
}
