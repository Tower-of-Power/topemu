// SPDX-License-Identifier: MPL-2.0
//! PAL presentation colour of GTIA codes (GTIA notes 29–31).
//!
//! GTIA's colour codes are the same in both television standards; only the
//! composite encoding differs, and PAL alternates the chroma phase by line
//! (note 31). A PAL receiver removes the alternation and averages the chroma
//! of neighbouring lines in its delay line, keeping each line's own luminance.
//!
//! The specification gives no PAL hue angles, saturation or luminance levels.
//! Until it does (U-3365), a code takes the luminance and colour difference of
//! note 30, decoded with no display correction, because the correction there is
//! an NTSC calibration. Which lines are averaged, with what weights, and what
//! happens beside a blank line are U-3366.
//!
//! # References
//!
//! - `crates/top-gtia/src/lib.rs`, notes 29–31.
//! - `docs/unknowns/U-3365-a8-pal-palette.md`.
//! - `docs/unknowns/U-3366-a8-pal-line-mixing.md`.

use crate::a5200::{matrix, signal, uncorrected};

/// XRGB8888 of a line with colour code `current` whose previous line carries
/// `previous`: the luminance of the first and the mean chroma of both. A code
/// holds the hue in bits 7–4 and the luminance in bits 3–0.
pub(super) fn mixed(current: u8, previous: u8) -> u32 {
    let (y, [i, q]) = signal(usize::from(current));
    let (_, [previous_i, previous_q]) = signal(usize::from(previous));
    uncorrected(matrix(y, [(i + previous_i) / 2, (q + previous_q) / 2]))
}

/// XRGB8888 of one colour code inside an area of that colour, where line mixing
/// changes nothing. A code holds the hue in bits 7–4 and the luminance in bits
/// 3–0.
#[must_use]
pub fn a8_pal_colour(code: u8) -> u32 {
    mixed(code, code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{A5200Palette, a5200::colour};

    #[test]
    fn a_uniform_area_has_the_uncorrected_note_30_colours() {
        for code in 0..=u8::MAX {
            assert_eq!(
                a8_pal_colour(code),
                colour(&A5200Palette::Reference, usize::from(code))
            );
        }
        // Level 0 is below black and level 15 of hue 0 is Y' = 1.
        assert_eq!(a8_pal_colour(0x00), 0x00_00_00);
        assert_eq!(a8_pal_colour(0x0f), 0xff_ff_ff);
    }

    #[test]
    fn mixing_keeps_the_luminance_and_averages_the_chroma() {
        // Level 8 is 14161 of the ladder's 27463, and 425984 is 104 * 4096,
        // so in Q12 Y' = (425984 * 14161 / 27463 - 4 * 4096) / 100 = 2032,
        // and 2032 * 255 / 4096 rounds to 127.
        assert_eq!(a8_pal_colour(0x08), 0x7f_7f_7f);
        // Hue 1 is I = 446, Q = -687. R' = 2032 + 0, G' = 2032 + 323,
        // B' = 2032 - 1664: 127, 147, 23.
        assert_eq!(a8_pal_colour(0x18), 0x7f_93_17);
        // Beside a grey line, I = 223, Q = -343: R' = 2032, G' = 2193,
        // B' = 1201, which are 127, 137, 75. Either line can be the grey one.
        assert_eq!(mixed(0x18, 0x08), 0x7f_89_4b);
        assert_eq!(mixed(0x08, 0x18), 0x7f_89_4b);
        // The previous line gives chroma only, whatever its luminance. Above
        // hue 1 at level 8, black changes the result as grey 8 does.
        assert_eq!(mixed(0x18, 0x00), 0x7f_89_4b);
        // Grey at level 10 has Y' = 2643. Under hue 1 at level 8 it has
        // R' = 2643, G' = 2804, B' = 1812: 165, 175, 113.
        assert_eq!(mixed(0x0a, 0x18), 0xa5_af_71);
    }
}
