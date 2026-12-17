// SPDX-License-Identifier: MPL-2.0
//! The board-supplied raster grid (spec section 9.1).
//!
//! The chip counts time in integer ticks of the grid its board runs on. The
//! board states how many ticks make one master clock and which grid domain
//! those ticks belong to. Every slot label of section 5.2 is a count of master
//! clocks, so the labels are written once below and scale with the board.

use crate::raster::{DOTS, LINES};
use core::cmp::Ordering;
use top_time::{DomainId, ForeignDomain, NgcdTimebase, Time};

/// Master clocks per dot (the dot clock is the master divided by four).
const DOT_CLOCKS: u64 = 4;
/// Master clocks per field: 384 dots of 4 clocks on 264 lines.
const FIELD_CLOCKS: u64 = DOT_CLOCKS * DOTS as u64 * LINES as u64;
/// Label 1,146: sprite and fix output, preparation and the timer reload (68000 cycle 573).
const LINE_SAMPLE_CLOCKS: u64 = 1_146;
/// Label 1,424: the readable V counter advances (68000 cycle 712).
const V_ADVANCE_CLOCKS: u64 = 1_424;
/// Label 58: the `VBlank` request and the animation tick (68000 cycle 29).
const LATCH_CLOCKS: u64 = 58;
/// Lines from the field cut to the animation tick (physical line 8).
const ANIMATION_LINES: u64 = 24;
/// Lines from the field cut to the first, priming sprite preparation (line 6).
const FIRST_RENDER_LINES: u64 = 22;
/// Lines from the field cut to the last sprite preparation (line 247 plus two).
const LAST_RENDER_LINES: u64 = 263;

/// Time grid and slot origin of one board, as the chip's device clock input.
///
/// Field start phase and the readable V origin stay the demo phase for every
/// board (section 9.1), so the grid carries only the domain and the tick count
/// of a master clock. Neo Geo CD supplies [`BoardGrid::NGCD`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoardGrid {
    domain: DomainId,
    master: u64,
}

impl BoardGrid {
    /// The Neo Geo CD profile: 294 ticks per master clock on the NGCD domain.
    pub const NGCD: Self = Self::new(DomainId::Ngcd, NgcdTimebase::MASTER);

    /// A board grid of `master` ticks per 24 MHz-class master clock.
    ///
    /// # Panics
    /// If `master` is zero or so large that a field of ticks overflows `u64`.
    #[must_use]
    pub const fn new(domain: DomainId, master: u64) -> Self {
        assert!(
            master != 0 && master <= u64::MAX / (2 * FIELD_CLOCKS),
            "master clock ticks out of range"
        );
        Self { domain, master }
    }

    #[must_use]
    pub const fn domain(self) -> DomainId {
        self.domain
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

    /// Ticks per field.
    #[must_use]
    pub const fn field(self) -> u64 {
        LINES as u64 * self.line()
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
        self.line() + LATCH_CLOCKS * self.master
    }

    /// Phase within a field of the animation tick.
    #[must_use]
    pub const fn animation_slot(self) -> u64 {
        ANIMATION_LINES * self.line() + LATCH_CLOCKS * self.master
    }

    /// Phase within a field of the first sprite preparation.
    #[must_use]
    pub const fn first_render(self) -> u64 {
        FIRST_RENDER_LINES * self.line() + self.line_sample()
    }

    /// Phase within a field of the last sprite preparation.
    #[must_use]
    pub const fn last_render(self) -> u64 {
        LAST_RENDER_LINES * self.line() + self.line_sample()
    }

    /// Run `f` with this grid, and with the constant `NGCD` grid when this is it.
    ///
    /// The raster divides by the field, line and dot lengths on every event. On
    /// the Neo Geo CD grid those are compile-time constants, so the division
    /// folds to a multiply as it did before the grid became an input. A board
    /// with another grid takes the general path. Both arms run the same code.
    #[inline]
    pub(crate) fn specialized<R>(self, f: impl FnOnce(Self) -> R) -> R {
        if self.master == Self::NGCD.master {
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
