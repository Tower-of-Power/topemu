// SPDX-License-Identifier: MPL-2.0
//! Output windows shared by the Atari 5200 and XEGS.
//!
//! **Hidden** shows colour clocks 44–211 and scan lines 8–247, inclusive.
//! Atari800 documents a 336-high-resolution-pixel TV width \[1]. Centring
//! those 168 colour clocks on GTIA's playfield centre at clock 128 \[2]
//! gives the half-open interval 44..212. Confidence is high for the window
//! convention. Actual CRT overscan varies by set. A wide scrolled playfield
//! loses its outermost clocks, including any late-fetch edge fragments \[2].
//!
//! **Shown** covers clocks 34–221 on the same scan lines. The GTIA aperture
//! ends at clock 222, where horizontal blank begins \[2]. Both options keep
//! the existing 240 visible lines (PAL and NTSC).
//!
//! ## References
//!
//! 1. Atari800 user manual, `-horiz-area tv`,
//!    <https://manpages.debian.org/bookworm/atari800/atari800.1.en.html>.
//! 2. Avery Lee, *Altirra Hardware Reference Manual*, pp. 69–70, 132, 137, 141,
//!    <https://www.atari800xl.eu/docs/reference/altirra-hardware-reference-manual.pdf>.
//!    TopEmu's chip specification is in `crates/top-gtia/src/lib.rs:25` and
//!    `crates/top-antic/src/lib.rs:262`.

use core::{num::NonZeroU64, ops::Range};

use top_host_api::Ratio;

pub(crate) const RASTER_WIDTH: usize = 456;
pub(crate) const VISIBLE_CLOCKS: Range<usize> = 34..222;
pub(crate) const VISIBLE_LINES: Range<usize> = 8..248;
const TV_CLOCKS: Range<usize> = 44..212;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AtariCrop {
    /// TV picture with overscan cropped.
    #[default]
    Active,
    /// Entire displayable GTIA aperture, including the overscan borders.
    Overscan,
    /// Full raster with blanking, for callers that request a raw picture.
    FullRaster,
}

impl AtariCrop {
    pub(crate) fn bounds(self, height: usize) -> (Range<usize>, Range<usize>) {
        let clocks = match self {
            Self::Active => TV_CLOCKS,
            Self::Overscan => VISIBLE_CLOCKS,
            Self::FullRaster => return (0..RASTER_WIDTH, 0..height),
        };
        (2 * clocks.start..2 * clocks.end, VISIBLE_LINES)
    }

    pub(crate) const fn top_line(self) -> u16 {
        match self {
            Self::Active | Self::Overscan => 8,
            Self::FullRaster => 0,
        }
    }
}

/// Keep the NTSC TV pixel shape implied by the previous 376 × 240, 4:3
/// displayable aperture across all crops.
pub(crate) fn ntsc_aspect(width: u32, height: u32) -> Ratio {
    Ratio {
        numerator: u64::from(width) * 40,
        denominator: NonZeroU64::new(u64::from(height) * 47).unwrap(),
    }
}
