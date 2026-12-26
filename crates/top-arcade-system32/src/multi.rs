// SPDX-License-Identifier: MPL-2.0
//! Multi 32 expansion wiring, separate from the single-screen board.
//!
//! The 40 MHz board fits a `µPD70632` with 24 decoded address lines and
//! one 10 MHz 315-5560. The first MiB is fixed. Two 512 KiB windows
//! select pages from sample byte zero. B0 I/O splits the page numbers.
//! A distinct memory strobe can drive both selects on equipped boards.
//! No second monitor or machine profile is enabled here.
//!
//! U-5741 covers page sampling. U-5750 covers the two outputs.
//! Single-source, docs/research/system32/README.md:39-56,514-523,
//! MAME 163c0f30944484b8689670514e2d4e06ffbf1f40,
//! src/mame/sega/segas32.cpp:1011-1022,1254-1272,5963-5969.

use top_multipcm::SampleBus;
use top_state::Pod;

pub const CPU: top_v60::Variant = top_v60::Variant::Upd70632;
pub const ADDRESS_MASK: u32 = 0xff_ffff;
pub const MASTER_HZ: u32 = 40_000_000;
pub const PCM_HZ: u32 = MASTER_HZ / 4;

#[derive(Clone, Copy, Default, Pod)]
pub struct Pages {
    #[id(1)]
    #[range(0..8)]
    low: u8,
    #[id(2)]
    #[range(0..8)]
    high: u8,
}

impl Pages {
    pub fn split(&mut self, data: u8) {
        self.low = data & 7;
        self.high = (data >> 3) & 7;
    }

    pub fn common(&mut self, data: u8) {
        self.low = data & 7;
        self.high = self.low;
    }

    #[must_use]
    pub fn bus(self, samples: &[u8]) -> impl SampleBus + '_ {
        move |address: u32| {
            let at = address as usize & 0x1f_ffff;
            let resolved = match at >> 19 {
                2 => usize::from(self.low) * 0x8_0000 + (at & 0x7_ffff),
                3 => usize::from(self.high) * 0x8_0000 + (at & 0x7_ffff),
                _ => at,
            };
            samples.get(resolved).copied().unwrap_or(0xff)
        }
    }
}
