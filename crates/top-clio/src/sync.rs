// SPDX-License-Identifier: MPL-2.0
//! CORE1 raster timing and the watchdog baseline (CLIO §§3, 5).

use crate::Clio;
use crate::state::LINE_MASK;

const VINT_FIRST_DOT: u16 = 4;
const VINT_LAST_DOT: u16 = 6;
pub(crate) const WDOG_EXPIRY: u8 = 10;

/// Pulses observed during a raster advance. Batched advances combine pulses
/// with OR. Advance by one deadline at a time to preserve their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "Independent hardware signals"
)]
pub struct ClioSyncEvents {
    pub pcsc: bool,
    pub vint0: bool,
    pub vint1: bool,
    pub field_end: bool,
    pub watchdog_reset: bool,
}

impl ClioSyncEvents {
    const NONE: Self = Self {
        pcsc: false,
        vint0: false,
        vint1: false,
        field_end: false,
        watchdog_reset: false,
    };

    fn merge(&mut self, other: Self) {
        self.pcsc |= other.pcsc;
        self.vint0 |= other.vint0;
        self.vint1 |= other.vint1;
        self.field_end |= other.field_end;
        self.watchdog_reset |= other.watchdog_reset;
    }
}

impl Clio {
    /// Returns the number of dots in each line of the configured standard.
    #[must_use]
    pub const fn line_dots(&self) -> u16 {
        self.state.standard.line_dots()
    }

    /// Returns the number of lines in the current field.
    #[must_use]
    pub const fn field_lines(&self) -> u16 {
        self.state.standard.field_lines(self.state.f0_odd)
    }

    /// Writes the diagnostic horizontal count, normalizing it to the line.
    pub fn set_hcnt(&mut self, count: u16) {
        self.state.hcnt = (count & LINE_MASK) % self.line_dots();
    }

    /// Writes the diagnostic vertical count and parity from the `VCNT` word.
    /// The count is bounded to the modeled field plus the sync margin.
    pub fn set_vcnt(&mut self, value: u16) {
        self.state.f0_odd = value & (1 << 11) != 0;
        self.state.vcnt = (value & LINE_MASK).min(self.field_lines() + 3);
    }

    /// Advances directly to the next line, evaluating its VINT compares.
    /// Any pending sample for the current line is skipped; callers should only
    /// skip provably moot lines. A returned watchdog request is applied by the
    /// board.
    #[must_use]
    pub fn advance_line(&mut self) -> ClioSyncEvents {
        let mut events = self.start_line();
        events.merge(self.compare_vint());
        events
    }

    /// Advances dot timing, pulsing PCSC at line start and sampling VINT
    /// once per line at dot 4 within the specified 4–6 dot window (U-1046).
    /// The board should split advances at reset deadlines to apply the reset
    /// before later raster effects.
    #[must_use]
    pub fn advance_dots(&mut self, mut dots: u32) -> ClioSyncEvents {
        let mut events = ClioSyncEvents::NONE;
        while dots != 0 {
            let hcnt = self.state.hcnt;
            let compare = !self.state.vint_sampled && hcnt < VINT_LAST_DOT;
            let deadline = if compare {
                VINT_FIRST_DOT.max(hcnt + 1)
            } else {
                self.line_dots()
            };
            let advance = dots.min(u32::from(deadline - hcnt));
            self.state.hcnt += u16::try_from(advance).unwrap_or(u16::MAX);
            dots -= advance;
            if self.state.hcnt == self.line_dots() {
                events.merge(self.start_line());
            } else if compare && self.state.hcnt == deadline {
                events.merge(self.compare_vint());
            }
        }
        events
    }

    pub(crate) fn wdog_pin(&self) -> bool {
        self.force_watchdog() || self.state.wdog_count == WDOG_EXPIRY
    }

    fn start_line(&mut self) -> ClioSyncEvents {
        self.state.hcnt = 0;
        self.state.vint_sampled = false;
        self.state.vcnt += 1;
        let field_end = self.state.vcnt >= self.field_lines();
        let watchdog_reset = if field_end {
            self.state.vcnt = 0;
            self.state.f0_odd = !self.state.f0_odd;
            self.step_watchdog()
        } else {
            false
        };
        ClioSyncEvents {
            pcsc: true,
            vint0: false,
            vint1: false,
            field_end,
            watchdog_reset,
        }
    }

    fn compare_vint(&mut self) -> ClioSyncEvents {
        self.state.vint_sampled = true;
        let vint0 = self.state.vcnt == self.state.vint0;
        let vint1 = self.state.vcnt == self.state.vint1;
        self.raise_int0(u32::from(vint0) | (u32::from(vint1) << 1));
        ClioSyncEvents {
            pcsc: false,
            vint0,
            vint1,
            field_end: false,
            watchdog_reset: false,
        }
    }

    fn step_watchdog(&mut self) -> bool {
        // Vertical-clocked counter (lib.rs:520) with a digital pin model pending U-1050.
        if !self.state.wdog_armed || self.state.wdog_count == WDOG_EXPIRY {
            return false;
        }
        if self.force_watchdog() {
            self.state.wdog_count = WDOG_EXPIRY;
        } else {
            self.state.wdog_count += 1;
        }
        self.state.wdog_count == WDOG_EXPIRY
    }
}
