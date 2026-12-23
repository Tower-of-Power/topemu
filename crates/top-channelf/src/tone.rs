// SPDX-License-Identifier: MPL-2.0
//! The tone circuit: a multiplexer that passes one tap of the vertical row
//! counter, chosen by port 5 bits 7 and 6 (crate header quirk 6).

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
