// SPDX-License-Identifier: MPL-2.0
//! The tone circuit: a multiplexer that passes one tap of the vertical row
//! counter, chosen by port 5 bits 7 and 6, and the decay of the sound after a tone is
//! selected (crate header quirk 6).

use top_state::{Pod, StateError};

use crate::ports::PORT5_TONE;

/// Row-counter bit 1 ("2V"): a square wave with a period of 4 rows.
const TAP_2V: u8 = 0x02;
/// Row-counter bit 2 ("4V"): a period of 8 rows.
const TAP_4V: u8 = 0x04;
/// Row-counter bits 3 and 5 ("8V" and "32V"), both needed for the low tone.
const TAP_8V_AND_32V: u8 = 0x28;

/// The level at the multiplexer output for a port 5 latch value and the
/// current row of the vertical counter (0 to 65 on the first NTSC board).
///
/// Select 0 is silence; 1 gives about 1 kHz and 2 about 500 Hz on NTSC, each
/// with one stretched phase per frame because the counter resets at row 66;
/// 3 gives two pulses per frame, during rows 40 to 47 and 56 to 63.
#[must_use]
pub const fn level(port5_latch: u8, row: u8) -> bool {
    match (port5_latch & PORT5_TONE) >> 6 {
        1 => row & TAP_2V != 0,
        2 => row & TAP_4V != 0,
        3 => row & TAP_8V_AND_32V == TAP_8V_AND_32V,
        _ => false,
    }
}

/// Envelope value right after a tone is selected, as a 16.16 fraction.
const FULL: u32 = 0xffff_0000;
/// What remains of the envelope after one scanline of 112 CPU clocks, in
/// 1/65536: a half-life of 9 ms, the figure one emulator gives as measured.
/// Another uses about 8 ms (U-4102).
const DECAY_PER_LINE: u64 = 65_221;

/// The charge of the RC stage behind the multiplexer.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Envelope {
    /// Port 5 bits 7 and 6 as last seen.
    #[id(1)]
    pub select: u8,
    /// The remaining amplitude as a 16.16 fraction.
    #[id(2)]
    pub charge: u32,
}

impl Envelope {
    /// Silence.
    pub const POWER_ON: Self = Self {
        select: 0,
        charge: 0,
    };

    /// Follows the port 5 latch: another tone starts at full amplitude,
    /// silence is immediate, and the same tone again changes nothing.
    pub fn write_port5(&mut self, latch: u8) {
        let select = latch & PORT5_TONE;
        if select != self.select {
            self.select = select;
            self.charge = if select == 0 { 0 } else { FULL };
        }
    }

    /// # Errors
    /// Rejects a selection or a charge this stage cannot hold.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.select & !PORT5_TONE != 0
            || self.charge > FULL
            || (self.select == 0 && self.charge != 0)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// One scanline of decay.
    pub fn end_line(&mut self) {
        let charge = (u64::from(self.charge) * DECAY_PER_LINE) >> 16;
        self.charge = u32::try_from(charge).unwrap_or(FULL);
    }

    /// The output amplitude for a multiplexer level.
    #[must_use]
    pub const fn output(&self, level: bool) -> u16 {
        if level {
            let [high, low, ..] = self.charge.to_be_bytes();
            u16::from_be_bytes([high, low])
        } else {
            0
        }
    }
}
