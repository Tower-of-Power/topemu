// SPDX-License-Identifier: MPL-2.0
//! The board-supplied raster grid (spec section 9.1).
//!
//! The chip counts time in integer ticks of the grid its board runs on. The
//! board states how many ticks make one master clock and which grid domain
//! those ticks belong to. Every slot label of section 5.2 is a count of master
//! clocks, so the labels are written once below and scale with the board.

use crate::raster::{
    DOTS, FIELD_CUT_LINE, FIRST_VISIBLE_LINE, LINES, NTSC_V_START, PAL_FIELD_CUT_LINE,
    PAL_FIRST_VISIBLE_LINE, PAL_LINES, PAL_TIMER_STOP_END_LINE, PAL_TIMER_STOP_START_LINE,
    PAL_V_START, WRAP_DOTS,
};
use crate::{HEIGHT, PAL_HEIGHT};
use core::cmp::Ordering;
use top_time::{DomainId, ForeignDomain, NgcdTimebase, Time};

/// Master clocks per dot (the dot clock is the master divided by four).
const DOT_CLOCKS: u64 = 4;
/// Label 1,146: sprite and fix output, preparation and the timer reload (68000 cycle 573).
const LINE_SAMPLE_CLOCKS: u64 = 1_146;
/// Label 1,424: the readable V counter advances (68000 cycle 712).
const V_ADVANCE_CLOCKS: u64 = 1_424;
/// Label 58: the `VBlank` request and the animation tick (68000 cycle 29).
const LATCH_CLOCKS: u64 = 58;
/// Lines from the NTSC field cut to the animation tick (physical line 8).
const NTSC_ANIMATION_LINES: u64 = 24;
/// Lines from the NTSC field cut to the first, priming sprite preparation (line 6).
const NTSC_FIRST_RENDER_LINES: u64 = 22;
/// Lines from the NTSC field cut to the last sprite preparation (line 247 plus two).
const NTSC_LAST_RENDER_LINES: u64 = 263;
/// Lines from the PAL field cut (`$0C8`, line 0) to the animation tick (`$100`, line 56).
const PAL_ANIMATION_LINES: u64 = PAL_FIRST_VISIBLE_LINE as u64;
/// Lines from the PAL field cut to the first, priming sprite preparation (line 54).
const PAL_FIRST_RENDER_LINES: u64 = (PAL_FIRST_VISIBLE_LINE - 2) as u64;
/// Lines from the PAL field cut to the last sprite preparation (line 311).
const PAL_LAST_RENDER_LINES: u64 = (PAL_LINES - 1) as u64;

/// Time grid and slot origin of one board, as the chip's device clock input.
///
/// NTSC keeps the demo phase and 264-line geometry (section 9.1). PAL selects
/// the LSPC2-A2 312-line geometry (`$0C8..=$1FF`) and 320×256 active aperture
/// (section 9.7). Neo Geo CD supplies [`BoardGrid::NGCD`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoardGrid {
    domain: DomainId,
    master: u64,
    pal: bool,
}

impl BoardGrid {
    /// The Neo Geo CD profile: 294 ticks per master clock on the NGCD domain.
    pub const NGCD: Self = Self::new(DomainId::Ngcd, NgcdTimebase::MASTER);

    /// An NTSC board grid of `master` ticks per 24 MHz-class master clock.
    ///
    /// # Panics
    /// If `master` is zero or so large that the timer wrap (2^32 dots, doubled
    /// for headroom) or a field of ticks overflows `u64`.
    #[must_use]
    pub const fn new(domain: DomainId, master: u64) -> Self {
        assert!(
            master != 0 && master <= u64::MAX / (2 * WRAP_DOTS * DOT_CLOCKS),
            "master clock ticks out of range"
        );
        Self {
            domain,
            master,
            pal: false,
        }
    }

    /// A PAL (LSPC2-A2, `VMODE = 1`) board grid of `master` ticks per master clock.
    ///
    /// # Panics
    /// If `master` is zero or so large that the timer wrap (2^32 dots, doubled
    /// for headroom) or a field of ticks overflows `u64`.
    #[must_use]
    pub const fn new_pal(domain: DomainId, master: u64) -> Self {
        assert!(
            master != 0 && master <= u64::MAX / (2 * WRAP_DOTS * DOT_CLOCKS),
            "master clock ticks out of range"
        );
        Self {
            domain,
            master,
            pal: true,
        }
    }

    #[must_use]
    pub const fn domain(self) -> DomainId {
        self.domain
    }

    /// Whether this grid uses the LSPC2-A2 PAL raster (`VMODE = 1`).
    #[must_use]
    pub const fn is_pal(self) -> bool {
        self.pal
    }

    /// Ticks per master clock.
    #[must_use]
    pub const fn master(self) -> u64 {
        self.master
    }

    /// Ticks per dot.
    #[must_use]
    pub const fn dot(self) -> u64 {
        DOT_CLOCKS * self.master
    }

    /// Ticks per line.
    #[must_use]
    pub const fn line(self) -> u64 {
        DOTS as u64 * self.dot()
    }

    /// Total scanlines per field (264 NTSC, 312 PAL).
    #[must_use]
    pub const fn lines(self) -> usize {
        if self.pal { PAL_LINES } else { LINES }
    }

    /// Active vertical height in pixels (224 NTSC, 256 PAL).
    #[must_use]
    pub const fn active_height(self) -> usize {
        if self.pal { PAL_HEIGHT } else { HEIGHT }
    }

    /// First active scanline in physical line coordinates (24 NTSC, 56 PAL).
    #[must_use]
    pub const fn first_visible_line(self) -> usize {
        if self.pal {
            PAL_FIRST_VISIBLE_LINE
        } else {
            FIRST_VISIBLE_LINE
        }
    }

    /// Physical line index of the field cut (248 / `$1F0` NTSC, 0 / `$0C8` PAL).
    #[must_use]
    pub const fn field_cut_line(self) -> usize {
        if self.pal {
            PAL_FIELD_CUT_LINE
        } else {
            FIELD_CUT_LINE
        }
    }

    /// Starting value of the 9-bit `RASTERC` counter (`$0F8` NTSC, `$0C8` PAL).
    #[must_use]
    pub const fn v_start(self) -> u16 {
        if self.pal { PAL_V_START } else { NTSC_V_START }
    }

    /// Subtracted from physical line to obtain `logical_y` (`V - $100`).
    #[must_use]
    pub const fn logical_y_offset(self) -> usize {
        if self.pal { PAL_FIRST_VISIBLE_LINE } else { 8 }
    }

    /// First physical line on which sprite preparation runs (6 NTSC, 54 PAL).
    #[must_use]
    pub const fn first_render_line(self) -> usize {
        if self.pal {
            PAL_FIRST_VISIBLE_LINE - 2
        } else {
            6
        }
    }

    /// Ticks per field.
    #[must_use]
    pub const fn field(self) -> u64 {
        self.lines() as u64 * self.line()
    }

    /// Phase within a line of the output, preparation and reload slot.
    #[must_use]
    pub const fn line_sample(self) -> u64 {
        LINE_SAMPLE_CLOCKS * self.master
    }

    /// Phase within a line at which the readable V counter advances.
    #[must_use]
    pub const fn v_advance(self) -> u64 {
        V_ADVANCE_CLOCKS * self.master
    }

    /// Phase within a field of the `VBlank` request.
    #[must_use]
    pub const fn vblank_slot(self) -> u64 {
        if self.pal {
            LATCH_CLOCKS * self.master
        } else {
            self.line() + LATCH_CLOCKS * self.master
        }
    }

    /// Phase within a field of the animation tick.
    #[must_use]
    pub const fn animation_slot(self) -> u64 {
        let lines = if self.pal {
            PAL_ANIMATION_LINES
        } else {
            NTSC_ANIMATION_LINES
        };
        lines * self.line() + LATCH_CLOCKS * self.master
    }

    /// Phase within a field of the first sprite preparation.
    #[must_use]
    pub const fn first_render(self) -> u64 {
        let lines = if self.pal {
            PAL_FIRST_RENDER_LINES
        } else {
            NTSC_FIRST_RENDER_LINES
        };
        lines * self.line() + self.line_sample()
    }

    /// Phase within a field of the last sprite preparation.
    #[must_use]
    pub const fn last_render(self) -> u64 {
        let lines = if self.pal {
            PAL_LAST_RENDER_LINES
        } else {
            NTSC_LAST_RENDER_LINES
        };
        lines * self.line() + self.line_sample()
    }

    /// Field-relative inclusive start dot of the PAL `REG_TIMERSTOP` pause window (`$0D0`).
    #[must_use]
    pub const fn timer_stop_start_dot(self) -> u64 {
        PAL_TIMER_STOP_START_LINE as u64 * DOTS as u64
    }

    /// Field-relative exclusive end dot of the PAL `REG_TIMERSTOP` pause window (`$100`).
    #[must_use]
    pub const fn timer_stop_end_dot(self) -> u64 {
        PAL_TIMER_STOP_END_LINE as u64 * DOTS as u64
    }

    /// Run `f` with this grid, and with the constant `NGCD` grid when this is it.
    ///
    /// The raster divides by the field, line and dot lengths on every event. On
    /// the Neo Geo CD grid those are compile-time constants, so the division
    /// folds to a multiply as it did before the grid became an input. A board
    /// with another grid takes the general path. Both arms run the same code.
    #[inline]
    pub(crate) fn specialized<R>(self, f: impl FnOnce(Self) -> R) -> R {
        if !self.pal
            && self.master == Self::NGCD.master
            && self.domain as u8 == Self::NGCD.domain as u8
        {
            f(Self::NGCD)
        } else {
            f(self)
        }
    }

    /// The tick count of `time` on this grid.
    ///
    /// # Errors
    /// [`ForeignDomain`] when the time belongs to another grid.
    pub const fn edge(self, time: Time) -> Result<u64, ForeignDomain> {
        time.edge_on(self.domain)
    }

    /// Orders two times of this grid. Both operands are checked, first then
    /// second, before any result, so a foreign time is rejected in either position.
    ///
    /// # Errors
    /// [`ForeignDomain`] when either time belongs to another grid.
    pub fn order(self, first: Time, second: Time) -> Result<Ordering, ForeignDomain> {
        let first = self.edge(first)?;
        let second = self.edge(second)?;
        Ok(first.cmp(&second))
    }
}
