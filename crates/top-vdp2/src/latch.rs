// SPDX-License-Identifier: MPL-2.0
//! When a register write takes effect. The rules and their sources are in
//! the crate header, quirks 2, 25 and 26.

use super::{Interlace, Registers, Vdp2, index, reg};

/// The point at which the chip reads a register for the picture.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LatchClass {
    /// The write acts at once.
    Immediate,
    /// Read at dot 0 of each active line: a write shows on the next line.
    Line,
    /// Read at dot 0 of the first active line: a write shows on the next
    /// field.
    Field,
}

/// Latch class of the register at `offset`.
///
/// TVMD has two: every field acts at once except that DISP going from 0 to 1
/// waits for the next field. A write to SCYN2 or SCYN3 also restarts the row
/// count of its plane: the next line shows the row written. BKTAU and LCTAU are
/// field-latched for the address, but bit 15 controls the per-line step.
#[must_use]
pub const fn latch_class(offset: u32) -> LatchClass {
    match offset & !1 {
        0..=0x00E => LatchClass::Immediate,
        reg::LSTA0U
        | reg::LSTA0L
        | reg::LSTA1U
        | reg::LSTA1L
        | reg::LCTAU
        | reg::LCTAL
        | reg::BKTAU
        | reg::BKTAL
        | reg::LWTA0U
        | reg::LWTA0L
        | reg::LWTA1U
        | reg::LWTA1L => LatchClass::Field,
        _ => LatchClass::Line,
    }
}

impl Registers {
    fn table_step(&self, upper: u32) -> u32 {
        if self.get(upper) & 0x8000 == 0 {
            0
        } else if self.interlace() == Interlace::DoubleDensity {
            2
        } else {
            1
        }
    }

    pub(crate) fn table_address(&self, upper: u32, line: u16, odd: bool) -> u32 {
        // Both LCTA and BKTA place the low word immediately after the high word.
        let base = u32::from(self.get(upper) & 3) << 16 | u32::from(self.get(upper + 2));
        let step = self.table_step(upper);
        (base + u32::from(line) * step + u32::from(step == 2 && !odd)) & 0x3_FFFF
    }

    /// Vertical coordinate increment of NBG0 or NBG1 with 8 fraction bits.
    #[must_use]
    pub const fn y_increment(&self, plane: usize) -> u32 {
        let first = index(reg::ZMYIN0) + (plane & 1) * 8;
        fixed(self.words[first] & 7, self.words[first + 1])
    }
}

/// An integer word and the fraction in the top byte of the next word, with 8
/// fraction bits.
pub(crate) const fn fixed(integer: u16, fraction: u16) -> u32 {
    let [high, low] = integer.to_be_bytes();
    let [fraction, _] = fraction.to_be_bytes();
    u32::from_be_bytes([0, high, low, fraction])
}

impl Vdp2 {
    /// A write to SCYN2 or SCYN3 loads the row counter of the plane.
    pub(crate) fn reload_rows(&mut self, offset: u32) {
        let plane = match offset & !1 {
            reg::SCYN2 => 2,
            reg::SCYN3 => 3,
            _ => return,
        };
        self.state.next_y[plane] =
            u32::from(self.state.registers.get(offset) & 0x7FF) + u32::from(self.lower_rows());
    }

    /// Take the vertical position of each normal plane for the line that
    /// starts now, and step the counters for the line after it.
    pub(crate) fn latch_line(&mut self) {
        self.latch_rotation();
        let registers = self.state.registers;
        let double = registers.interlace() == Interlace::DoubleDensity;
        let lower = double && !self.state.odd_field;
        let s = &mut self.state;
        for (upper, word) in [
            (reg::BKTAU, &mut s.back_word),
            (reg::LCTAU, &mut s.line_word),
        ] {
            *word = if s.line == 0 {
                registers.table_address(upper, 0, s.odd_field)
            } else {
                (*word + registers.table_step(upper)) & 0x3_FFFF
            };
        }
        for plane in 0..4 {
            let step = if plane < 2 {
                registers.y_increment(plane)
            } else {
                1
            };
            if s.line == 0 {
                let start = match plane {
                    0 | 1 => 0,
                    2 => u32::from(registers.get(reg::SCYN2) & 0x7FF),
                    _ => u32::from(registers.get(reg::SCYN3) & 0x7FF),
                };
                s.next_y[plane] = if lower { start + step } else { start };
            }
            s.line_y[plane] = s.next_y[plane];
            s.next_y[plane] = s.next_y[plane].wrapping_add(if double { 2 * step } else { step });
        }
    }
}
