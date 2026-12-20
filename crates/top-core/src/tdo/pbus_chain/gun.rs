// SPDX-License-Identifier: MPL-2.0
//! `GameGun` optical acquisition (PBUS spec §6).
//!
//! 1. `Load` transfers the preceding capture to the packet and arms the next
//!    sample. The sensor fires once when CLIO enters the calibrated aim dot.
//! 2. Use the SDK's profile-specific timer value and the implied 20 MHz
//!    rate to locate that dot relative to the nominal field origin. The
//!    PBUS packet records the calibrated counter with 31 pulses for an
//!    on-screen sample and zero for a miss. The beam only gates capture.
//! 3. CLIO settles before a coincident PBUS `Load`. The gun has no console
//!    interrupt or console H/V counter latch.
//!
//! The on-screen sample assumes illumination. Exact counter reset phase,
//! luminance response and line pulses are tracked in U-1072.
//!
//! References: `tdo/pbus.rs:195–201,451–502`, `top-clio/src/lib.rs:374–389`,
//! `docs/unknowns/U-1072-tdo-lightgun-timer-and-optics.md`.

use top_clio::Clio;
use top_state::Pod;
use top_time::{TdoStandard, TdoTimebase};

const COUNTER_HZ: u64 = 20_000_000;
const COUNTER_MAX: u32 = 0xF_FFFF;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(super) struct GunLatch {
    #[id(1)]
    pub(super) armed: Option<u32>,
    #[id(2)]
    pub(super) hit: Option<u32>,
}

impl GunLatch {
    pub(super) const CLEAR: Self = Self {
        armed: None,
        hit: None,
    };

    pub(super) fn valid(self, timing: GunTiming) -> bool {
        (self.armed.is_none() || self.hit.is_none())
            && self
                .armed
                .or(self.hit)
                .is_none_or(|value| timing.valid(value))
    }
}

/// A calibrated timer sample and the corresponding CLIO dot share the
/// same nominal field origin.
#[derive(Clone, Copy)]
pub(super) struct GunTiming {
    offset: u32,
    horizontal_ticks: u32,
    line_tenths: u32,
    width: u16,
    field_dots: u32,
    dot_period: u32,
    counter_period: u64,
}

impl GunTiming {
    pub(super) fn new(timebase: TdoTimebase) -> Self {
        let (offset, horizontal_ticks, line_tenths, width, lines) = match timebase.standard() {
            TdoStandard::Ntsc => (12_835, 1030, 12_707, 320, 262),
            TdoStandard::Pal => (58_995, 1051, 12_796, 388, 312),
        };
        // Admit aim points that exist in both field parities.
        let dot_period = timebase.dot();
        Self {
            offset,
            horizontal_ticks,
            line_tenths,
            width,
            field_dots: lines * (timebase.line() / dot_period),
            dot_period,
            counter_period: timebase.ticks_per_second() / COUNTER_HZ,
        }
    }

    pub(super) fn target(self, [x, y]: [u16; 2]) -> Option<u32> {
        let horizontal = u32::from(x) * self.horizontal_ticks * 10 / u32::from(self.width);
        let counter = self.offset + (u32::from(y) * self.line_tenths + horizontal) / 10;
        (x < self.width && self.valid(counter)).then_some(counter)
    }

    pub(super) fn dot(self, counter: u32) -> u64 {
        (u64::from(counter) * self.counter_period).div_ceil(u64::from(self.dot_period))
    }

    pub(super) fn valid(self, counter: u32) -> bool {
        (self.offset..=COUNTER_MAX).contains(&counter)
            && self.dot(counter) < u64::from(self.field_dots)
    }
}

/// Raster position after the last settled dot and the distance to wrap.
pub(super) struct Beam {
    current: u64,
    remaining: u64,
    edge: u64,
    period: u64,
}

impl Beam {
    pub(super) fn new(clio: &Clio, edge: u64, period: u64) -> Self {
        let line = u64::from(clio.peek_word(0x0034) & 0x07FF);
        let column = u64::from(clio.peek_word(0x0030));
        let stride = u64::from(clio.line_dots());
        let remaining_lines = u64::from(clio.field_lines()).saturating_sub(line).max(1);
        Self {
            current: line * stride + column,
            remaining: remaining_lines * stride - column,
            edge,
            period,
        }
    }

    pub(super) fn next(&self, dot: u64) -> u64 {
        let distance = if dot > self.current {
            dot - self.current
        } else {
            self.remaining + dot
        };
        self.edge.saturating_add(distance * self.period)
    }

    pub(super) const fn at(&self, dot: u64) -> bool {
        self.current == dot
    }
}
