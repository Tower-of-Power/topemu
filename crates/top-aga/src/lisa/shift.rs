// SPDX-License-Identifier: MPL-2.0
//! Lisa: the bit-plane shifters and the scroll comparison.
//!
//! [`Shifters::write`] takes the data of a plane, from DMA or from a register
//! write. [`Shifters::step`] runs one super-high-resolution pixel (one period
//! of the master crystal) and gives the plane bits of the picture at that
//! place, plane 1 in bit 0. [`super::color`] turns them into a colour.
//!
//! ```text
//! $110 + 2n BPLxDAT   data of a plane, the first pixel in the highest bit
//! $102 BPLCON1        15-14 PF2H7-6  13-12 PF2H1-0  11-10 PF1H7-6
//!                      9-8  PF1H1-0   7-4  PF2H5-2   3-0  PF1H5-2
//! ```
//!
//! (Official \[2].) A scroll value has eight bits, in super-high-resolution
//! pixels. The original chipset has only `H5-2`, in low-resolution pixels.
//!
//! # Behaviour and quirks
//!
//! 1. A write to `BPL1DAT` copies the data of all planes to holding registers.
//!    Data written to another plane after it waits for the next copy. (Official
//!    \[1]; consensus \[9]\[10]\[11].)
//! 2. The shifters load from the holding registers when the horizontal counter
//!    equals the scroll value in the bits that count the pixels of one word:
//!
//!    ```text
//!    period = bits in a word * length of a pixel     (pixel: 4, 2 or 1)
//!    load when (counter - scroll) mod period = 0 and the data is new
//!    ```
//!
//!    So the position does not depend on the slot of the fetch, and a scroll
//!    value as long as the period or longer wraps. (Single source \[9]
//!    `drawing.cpp:3102-3148, 7190-7210` for the exact comparison; \[10]
//!    `DeniseRegs.cpp:683-728` wraps the value in the same way. \[11] delays
//!    the data instead, which gives the same picture for whole lines.)
//! 3. Planes 1, 3, 5 and 7 use the scroll value of playfield 1 and planes 2,
//!    4, 6 and 8 that of playfield 2, also with one playfield. (Official \[1] for
//!    the planes; consensus \[9]\[10]\[11] for one playfield.)
//! 4. A load takes only the planes that `BPLCON0` selects at that moment. The
//!    others go on shifting, so that a plane switched off in the middle of a
//!    word still shows the rest of the word. (Consensus \[9]
//!    `linetoscr_common.cpp:1102-1130`, \[10] `Denise.cpp:182-215`. \[11]
//!    masks the planes at each write to `BPL1DAT`.)
//! 5. A shifter fills with zeros, so data that is not replaced in time is
//!    followed by background. (Consensus \[9]\[10]\[11].)
//! 6. The word width changes with the first `BPL1DAT` after a write to `FMODE`.
//!    (Single source \[9] `drawing.cpp:4296-4310`.)
//! 7. When `BPLCON0` selects more planes than the resolution and `FMODE` can
//!    fetch, no plane loads. (Single source \[9] `drawing.cpp:3306-3318`, the
//!    counterpart of quirk 8 of [`crate::slot`].)
//! 8. A loaded pixel is in the picture four super-high-resolution pixels after
//!    the load, see the delays in [`super`]. (Single source \[9].)
//! 9. A write by the Copper or the processor has one word. When `FMODE`
//!    selects wider data, the word is repeated ([`repeated`]). (\[10]
//!    `DeniseRegs.cpp:347-369`, and \[9] `custom.cpp:4350-4366` for `FMODE` 1;
//!    for 2 and 3 \[9] puts the last word of the bus first, `U-4993`.)
//!
//! # Known unknowns
//!
//! - `U-4902`: the delays, and with them quirks 6 and 8.
//! - `U-4993`: a register write to a wide data register.
//!
//! References are numbered in the crate header.

use top_state::pod_struct;

use super::{HIRES, SHRES, plane_count};
use crate::slot::Pattern;

/// Length of a pixel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Resolution {
    /// 140 ns.
    Low,
    /// 70 ns.
    High,
    /// 35 ns.
    SuperHigh,
}

impl Resolution {
    /// The resolution `BPLCON0` selects. `SHRES` wins over `HIRES`.
    /// (Consensus \[9]\[10]\[11].)
    #[must_use]
    pub const fn new(bplcon0: u16) -> Self {
        if bplcon0 & SHRES != 0 {
            Self::SuperHigh
        } else if bplcon0 & HIRES != 0 {
            Self::High
        } else {
            Self::Low
        }
    }

    /// Super-high-resolution pixels in a pixel.
    #[must_use]
    pub const fn length(self) -> u8 {
        match self {
            Self::Low => 4,
            Self::High => 2,
            Self::SuperHigh => 1,
        }
    }
}

/// The scroll values of playfields 1 and 2 in `BPLCON1`.
#[must_use]
pub fn scroll(bplcon1: u16) -> [u8; 2] {
    let [high, low] = bplcon1.to_be_bytes();
    let value = |high: u8, low: u8| ((high & 0x0C) << 4) | ((low & 0x0F) << 2) | (high & 3);
    [value(high, low), value(high >> 4, low >> 4)]
}

/// Words of 16 bits that `FMODE` puts in a data register: 1, 2 or 4.
fn words(fmode: u16) -> u8 {
    Pattern::new(0, fmode).block() / Pattern::new(0, 0).block()
}

/// The data register after a write of one word (quirk 9).
#[must_use]
pub fn repeated(value: u16, fmode: u16) -> u64 {
    let all = u64::from(value) * 0x0001_0001_0001_0001;
    match words(fmode) {
        1 => all & 0xFFFF_0000_0000_0000,
        2 => all & 0xFFFF_FFFF_0000_0000,
        _ => all,
    }
}

/// The registers as the shifters see them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Control {
    /// Length of a pixel.
    pub resolution: Resolution,
    /// Planes that load, 0 to 8 (quirk 7).
    pub planes: u8,
    /// Scroll values of the two playfields.
    pub scroll: [u8; 2],
}

impl Control {
    /// Decodes the registers.
    #[must_use]
    pub fn new(bplcon0: u16, bplcon1: u16, fmode: u16) -> Self {
        let planes = plane_count(bplcon0);
        let possible = planes <= Pattern::new(bplcon0, fmode).max_planes();
        Self {
            resolution: Resolution::new(bplcon0),
            planes: if possible { planes } else { 0 },
            scroll: scroll(bplcon1),
        }
    }
}

/// The data registers, holding registers and shifters of the eight planes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Shifters {
    /// `BPLxDAT`, plane 1 first. Data narrower than 64 bits is in the high
    /// bits.
    pub data: [u64; 8],
    /// The holding registers (quirk 1).
    pub holding: [u64; 8],
    /// The shifters. The pixel in the picture comes from the highest bit.
    pub shifter: [u64; 8],
    /// The holding registers have data that the playfield has not loaded.
    pub waiting: [bool; 2],
    /// Quarters of a pixel since the last shift of each playfield.
    pub phase: [u8; 2],
    /// Words in the holding registers (quirk 6): 0 for one, 1 for two and 2
    /// for four.
    pub width: u8,
    /// The pixels between shifter and picture (quirk 8), the next one in the
    /// highest byte.
    pub delay: u32,
}

pod_struct!(Shifters {
    1 => data: [u64; 8],
    2 => holding: [u64; 8],
    3 => shifter: [u64; 8],
    4 => waiting: [bool; 2],
    5 => phase: [u8; 2],
    6 => width: u8 => 0..3,
    7 => delay: u32,
});

impl Shifters {
    /// The state after reset.
    pub const RESET: Self = Self {
        data: [0; 8],
        holding: [0; 8],
        shifter: [0; 8],
        waiting: [false; 2],
        phase: [0; 2],
        width: 0,
        delay: 0,
    };
}

impl Default for Shifters {
    fn default() -> Self {
        Self::RESET
    }
}

impl Shifters {
    /// A write to `BPLxDAT` of `plane` (0 to 7). `data` starts at the highest
    /// bit; [`repeated`] prepares a write of one word.
    pub fn write(&mut self, plane: u8, data: u64, fmode: u16) {
        let plane = plane & 7;
        self.data[usize::from(plane)] = data;
        if plane == 0 {
            self.holding = self.data;
            self.waiting = [true; 2];
            self.width = words(fmode) / 2;
        }
    }

    /// Runs the pixel at `counter`, the horizontal counter in
    /// super-high-resolution pixels, and returns the plane bits in the
    /// picture there.
    pub fn step(&mut self, counter: u16, control: Control) -> u8 {
        let length = control.resolution.length();
        let period = (16_u16 << self.width.min(2)) * u16::from(length);
        for playfield in 0..2 {
            let phase = &mut self.phase[playfield];
            *phase = (*phase & 3) + 4 / length;
            if *phase >= 4 {
                *phase = 0;
                for shifter in self.shifter.iter_mut().skip(playfield).step_by(2) {
                    *shifter <<= 1;
                }
            }
            let start = u16::from(control.scroll[playfield]);
            if self.waiting[playfield] && (counter ^ start) & (period - 1) == 0 {
                self.waiting[playfield] = false;
                *phase = 0;
                let planes = self.shifter.iter_mut().zip(self.holding);
                for (shifter, holding) in planes
                    .take(usize::from(control.planes))
                    .skip(playfield)
                    .step_by(2)
                {
                    *shifter = holding;
                }
            }
        }
        let [shown, ..] = self.delay.to_be_bytes();
        self.delay = (self.delay << 8) | u32::from(self.pixel());
        shown
    }

    /// The highest bit of each shifter, plane 1 in bit 0.
    fn pixel(&self) -> u8 {
        self.shifter.iter().rev().fold(0, |bits, shifter| {
            (bits << 1) | u8::from(shifter >> 63 != 0)
        })
    }
}
