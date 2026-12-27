// SPDX-License-Identifier: MPL-2.0
//! FM-R view of video memory \[1, section 7.5] (quirks 59-61): the window of
//! single planes at `C0000h`, and the registers `CFF80h` to `CFF87h`, which are
//! also ports `FF80h` to `FF87h`. `CFF88h` reads the display register back
//! (quirk 74).
//!
//! The window shows page 0 as pixels of 16 colours. A byte holds one bit of
//! eight pixels, the first pixel in bit 7. The display register acts on layer 0,
//! [`Planes::show`].

use top_state::{MemBlock, Pod, StateError};

use super::field::Beam;
use super::layer::Row;

/// All four planes.
const ALL: u8 = 0x0f;
/// The second half of a page.
const HALF: usize = 0x2_0000;

/// The registers. Both places of a register reach the same one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Planes {
    /// `CFF81h`: the plane that a read gives in bits 7-6, the planes that a
    /// write changes in bits 3-0.
    #[id(1)]
    access: u8,
    /// `CFF82h`: the planes of layer 0 that show, one bit for each.
    #[id(2)]
    shown: u8,
    /// `CFF82h` bit 4: layer 0 shows the second half of page 0.
    #[id(3)]
    shown_half: bool,
    /// `CFF83h` bit 4: the window is in the second half of page 0.
    #[id(4)]
    half: bool,
}

impl Default for Planes {
    /// At power-on: writes change all planes, and all of them show.
    fn default() -> Self {
        Self {
            access: ALL,
            shown: ALL,
            shown_half: false,
            half: false,
        }
    }
}

impl Planes {
    /// Active plane bits and display half of page 0, even with readback off.
    #[must_use]
    pub const fn display(&self) -> (u8, bool) {
        (self.shown, self.shown_half)
    }

    /// A processor reset, by software or after a shutdown. What layer 0 shows
    /// stays, `single-source (Geartowns)`.
    pub fn processor_reset(&mut self) {
        *self = Self {
            shown: self.shown,
            shown_half: self.shown_half,
            ..Self::default()
        };
    }

    /// Read the register at an offset from `CFF80h`, `uptime` grid ticks after
    /// power-on. U-4743. `readback` is [`Output::readback`], U-4751.
    ///
    /// [`Output::readback`]: super::output::Output::readback
    #[must_use]
    pub fn read_register(&self, offset: u16, uptime: u64, readback: bool) -> u8 {
        match offset {
            1 => self.access,
            3 => u8::from(self.half) << 4,
            // The light pen, which the console does not have.
            4 => 0,
            6 => {
                let beam = Beam::at(uptime);
                let line = u8::from(!beam.horizontal_sync()) << 7;
                line | 0x10 | u8::from(beam.vertical_sync()) << 2
            }
            // The display register, with its bits in the places of a write.
            8 if readback => {
                let half = u8::from(self.shown_half) << 4;
                0x40 | (self.shown & 8) << 2 | half | self.shown & 7
            }
            _ => 0xff,
        }
    }

    /// Write the register at an offset from `CFF80h`.
    pub fn write_register(&mut self, offset: u16, value: u8) {
        match offset {
            1 => self.access = value,
            2 => {
                self.shown = value & 7 | value >> 2 & 8;
                self.shown_half = value & 0x10 != 0;
            }
            3 => self.half = value & 0x10 != 0,
            _ => {}
        }
    }

    /// Read a byte of the window, or a word at an even offset.
    #[must_use]
    pub fn read(&self, vram: &MemBlock, offset: u32, word: bool) -> u16 {
        let shift = self.access >> 6;
        let byte = |offset| {
            let place = self.place(offset);
            vram.bytes()[place..place + 4].iter().fold(0, |bits, pair| {
                let pair = pair >> shift;
                bits << 2 | (pair & 1) << 1 | pair >> 4 & 1
            })
        };
        let high = if word { byte(offset | 1) } else { 0 };
        u16::from_le_bytes([byte(offset), high])
    }

    /// Write a byte of the window, or a word at an even offset. The mask of
    /// port `0458h` has no effect, `consensus` \[3]\[4].
    pub fn write(&self, vram: &mut MemBlock, offset: u32, value: u16, word: bool) {
        let planes = self.access & ALL;
        let count = if word { 2 } else { 1 };
        for (offset, value) in (offset..).zip(value.to_le_bytes()).take(count) {
            let written = vram.update(self.place(offset), 4, |bytes| {
                for (pair, shift) in bytes.iter_mut().zip([6, 4, 2, 0]) {
                    let two = value >> shift;
                    let ones = [0, planes << 4, planes, planes * 0x11][usize::from(two & 3)];
                    *pair = *pair & !(planes * 0x11) | ones;
                }
            });
            debug_assert!(written, "a place outside video memory");
        }
    }

    /// Place in video memory of the four bytes that a byte of the window shows.
    const fn place(self, offset: u32) -> usize {
        (offset as usize & 0x7fff) * 4 + if self.half { HALF } else { 0 }
    }

    /// The row of layer 0 with the display register applied.
    #[must_use]
    pub const fn show(&self, row: Row) -> Row {
        row.in_half(self.shown_half).with_planes(self.shown)
    }

    /// Check a loaded state.
    ///
    /// # Errors
    /// No sequence of accesses leads to the state.
    pub fn validate(&self) -> Result<(), StateError> {
        if self.shown <= ALL {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

#[cfg(test)]
mod tests;
