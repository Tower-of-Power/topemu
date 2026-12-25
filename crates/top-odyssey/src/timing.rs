// SPDX-License-Identifier: MPL-2.0
//! Time grid, sync generator periods and scan position.
//!
//! The horizontal (703491) and vertical (703492) sync generators are
//! free-running RC oscillators, each with one factory trimmer (R38, R39).
//! The service manual gives 15,734 Hz and 60 Hz, 5 V pulses, as their
//! targets (6500-7). Plan decision D4 puts them on the project reference
//! grid with integer periods; decision D5 offers a locked and a free
//! vertical period (U-4243).
//!
//! 1. A window that is still open when its sync pulse comes again is cut
//!    there: the next pulse restarts the delay. This is a model choice, not
//!    a documented fact (U-4242).
//! 2. The sync pulse widths follow from two voltmeter readings on sheet
//!    6500-9: 0.3 V on the horizontal sync line and 0.1 V on the vertical
//!    one. A pulse of 4.85 V with that mean is 3.9 µs and 0.34 ms long. One
//!    printed digit allows 3.3 to 4.6 µs and 0.17 to 0.52 ms. The
//!    prototype had 4 to 5 µs and about 1 ms (U-4241).

use crate::derived;

/// Ticks per second of the project reference grid.
pub const TICKS_PER_SECOND: u64 = 161_079_525;

/// Nominal line period: 15,733.5 Hz against the manual's 15,734 Hz target.
pub const LINE_TICKS: u64 = 10_238;

/// Lines of a field when the vertical oscillator is locked.
pub const LOCKED_LINES: u64 = 262;

/// Locked field period: 262 lines, 60.05 Hz.
pub const LOCKED_FIELD_TICKS: u64 = LOCKED_LINES * LINE_TICKS;

/// Free field period: 60.000 Hz, about 262.2 lines.
pub const FREE_FIELD_TICKS: u64 = 2_684_659;

/// Horizontal sync width: 3.9 µs.
pub const H_SYNC_TICKS: u64 = derived::H_SYNC;

/// Vertical sync width: 0.34 ms, about five lines.
pub const V_SYNC_TICKS: u64 = derived::V_SYNC;

/// Convert a duration in nanoseconds to reference ticks, rounding down.
#[must_use]
pub const fn nanoseconds(ns: u64) -> u64 {
    ns * TICKS_PER_SECOND / 1_000_000_000
}

/// Time constant of a resistor and a capacitor, in reference ticks.
///
/// The product must stay below 2^64 / [`TICKS_PER_SECOND`]; the parts of
/// this console are far below it (33 kΩ and 220 µF is the largest pair).
#[must_use]
pub const fn rc_ticks(ohms: u64, microfarads: u64) -> u64 {
    ohms * microfarads * TICKS_PER_SECOND / 1_000_000
}

/// How the vertical oscillator relates to the horizontal one.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, top_state::Pod)]
#[repr(u8)]
pub enum VerticalLock {
    /// A field is a whole number of lines. Steady picture (default).
    #[default]
    Locked = 0,
    /// The vertical period is its own integer; lines per field drift.
    Free = 1,
}

/// Periods and pulse widths of the two sync generators, in ticks.
///
/// The two periods are also the two factory trimmers: a debugger may
/// detune them.
#[derive(Clone, Copy, Debug, Eq, PartialEq, top_state::Pod)]
pub struct SyncTiming {
    #[id(1)]
    pub line_ticks: u64,
    #[id(2)]
    pub field_ticks: u64,
    #[id(3)]
    pub h_sync_width: u64,
    #[id(4)]
    pub v_sync_width: u64,
}

impl SyncTiming {
    /// Nominal 60 Hz timing for the chosen vertical behaviour.
    #[must_use]
    pub const fn nominal(lock: VerticalLock) -> Self {
        Self {
            line_ticks: LINE_TICKS,
            field_ticks: match lock {
                VerticalLock::Locked => LOCKED_FIELD_TICKS,
                VerticalLock::Free => FREE_FIELD_TICKS,
            },
            h_sync_width: H_SYNC_TICKS,
            v_sync_width: V_SYNC_TICKS,
        }
    }

    /// Whether the periods can drive the model: nonzero, each sync pulse
    /// shorter than its period, and a field longer than a line.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.line_ticks > 0
            && self.h_sync_width < self.line_ticks
            && self.v_sync_width < self.field_ticks
            && self.field_ticks > self.line_ticks
    }
}

impl Default for SyncTiming {
    fn default() -> Self {
        Self::nominal(VerticalLock::Locked)
    }
}

/// A half-open interval of absolute ticks, `start..end`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, top_state::Pod)]
pub struct Window {
    #[id(1)]
    pub start: u64,
    #[id(2)]
    pub end: u64,
}

impl Window {
    /// The interval that contains nothing.
    pub const EMPTY: Self = Self { start: 0, end: 0 };

    #[must_use]
    pub const fn new(start: u64, end: u64) -> Self {
        Self { start, end }
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.start >= self.end
    }

    /// Whether the tick `at` is inside the interval.
    #[must_use]
    pub const fn contains(self, at: u64) -> bool {
        self.start <= at && at < self.end
    }

    /// The part common to both intervals, or [`Window::EMPTY`].
    #[must_use]
    pub const fn intersect(self, other: Self) -> Self {
        let start = if self.start > other.start {
            self.start
        } else {
            other.start
        };
        let end = if self.end < other.end {
            self.end
        } else {
            other.end
        };
        if start < end {
            Self { start, end }
        } else {
            Self::EMPTY
        }
    }

    /// Whether the two intervals share at least one tick.
    #[must_use]
    pub const fn overlaps(self, other: Self) -> bool {
        !self.intersect(other).is_empty()
    }
}

/// Where the scan is: the leading edges of the sync pulses that opened the
/// current line and the current field, in absolute ticks.
#[derive(Clone, Copy, Debug, Eq, PartialEq, top_state::Pod)]
pub struct Beam {
    #[id(1)]
    pub line_start: u64,
    #[id(2)]
    pub field_start: u64,
    /// Lines begun since the current vertical sync edge.
    #[id(3)]
    pub line_in_field: u32,
}

impl Beam {
    /// The scan at power-on: both oscillators fire at tick zero.
    pub const COLD: Self = Self {
        line_start: 0,
        field_start: 0,
        line_in_field: 0,
    };

    /// The scan with the line that starts at `line_start`, a whole number of
    /// lines after power-on.
    #[must_use]
    pub fn at(line_start: u64, timing: &SyncTiming) -> Self {
        let (line, field) = (timing.line_ticks.max(1), timing.field_ticks.max(1));
        let line_start = line_start - line_start % line;
        let field_start = line_start - line_start % field;
        let first = field_start.div_ceil(line);
        Self {
            line_start,
            field_start,
            line_in_field: u32::try_from(line_start / line - first).unwrap_or(u32::MAX),
        }
    }

    /// The whole current line.
    #[must_use]
    pub const fn line(self, timing: &SyncTiming) -> Window {
        Window::new(self.line_start, self.line_start + timing.line_ticks)
    }

    /// The vertical sync pulses that can touch the current line: the one that
    /// opened this field and the one that opens the next. With a free
    /// vertical oscillator the next one starts inside the last line.
    #[must_use]
    pub const fn vertical_sync(self, timing: &SyncTiming) -> [Window; 2] {
        let next = self.field_start + timing.field_ticks;
        [
            Window::new(self.field_start, self.field_start + timing.v_sync_width),
            Window::new(next, next + timing.v_sync_width),
        ]
    }

    /// Move to the next line. Returns true when a vertical sync edge fell
    /// at or before the new line's start, which opens a new field.
    pub fn advance(&mut self, timing: &SyncTiming) -> bool {
        self.line_start += timing.line_ticks;
        self.line_in_field = self.line_in_field.saturating_add(1);
        let mut new_field = false;
        while self.line_start >= self.field_start + timing.field_ticks {
            self.field_start += timing.field_ticks;
            self.line_in_field = 0;
            new_field = true;
        }
        new_field
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Beam, FREE_FIELD_TICKS, LINE_TICKS, LOCKED_FIELD_TICKS, SyncTiming, VerticalLock, Window,
        nanoseconds,
    };

    #[test]
    fn locked_field_is_262_lines() {
        assert_eq!(LOCKED_FIELD_TICKS, 2_682_356);
        let timing = SyncTiming::nominal(VerticalLock::Locked);
        assert!(timing.is_valid());
        let mut beam = Beam::COLD;
        let mut lines = 0;
        while !beam.advance(&timing) {
            lines += 1;
        }
        assert_eq!(lines, 261);
        assert_eq!(beam.line_in_field, 0);
    }

    #[test]
    fn free_fields_keep_their_period_without_drift() {
        let timing = SyncTiming::nominal(VerticalLock::Free);
        assert!(timing.is_valid());
        let mut beam = Beam::COLD;
        let mut fields = 0;
        let mut short_and_long = [0_u32; 2];
        for line in 1..=26_300_u64 {
            let lines_before = beam.line_in_field + 1;
            if beam.advance(&timing) {
                fields += 1;
                short_and_long[usize::from(lines_before == 263)] += 1;
                assert!(lines_before == 262 || lines_before == 263);
            }
            assert_eq!(beam.line_start, line * LINE_TICKS);
            assert_eq!(fields, beam.line_start / FREE_FIELD_TICKS);
            assert_eq!(beam.field_start, fields * FREE_FIELD_TICKS);
            assert_eq!(beam, Beam::at(beam.line_start, &timing));
        }
        // 262.2 lines on average: about one field in four is a line longer.
        assert!(short_and_long[0] > 3 * short_and_long[1]);
        assert!(short_and_long[1] > 0);
    }

    #[test]
    fn windows_intersect_as_half_open_intervals() {
        let a = Window::new(10, 20);
        assert_eq!(a.intersect(Window::new(15, 30)), Window::new(15, 20));
        assert!(!a.overlaps(Window::new(20, 30)));
        assert!(Window::EMPTY.is_empty());
        assert_eq!(nanoseconds(1_000_000_000), super::TICKS_PER_SECOND);
    }
}
