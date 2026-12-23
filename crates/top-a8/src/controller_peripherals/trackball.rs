// SPDX-License-Identifier: MPL-2.0
//! Native CX22/CX80 direction-and-clock profile (controller peripherals §1).
//!
//! Connect joystick-mode units as a digital joystick. CX80 revisions with
//! ST-compatible quadrature are outside the XEGS scope (U-3375).

use top_state::pod_struct;

use super::STEP;

/// Absolute encoder deadline, pending Q16 steps and held jack levels.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TrackballState {
    next: Option<u64>,
    pending: [i64; 2],
    levels: u8,
    fire: [bool; 2],
}

pod_struct!(TrackballState {
    1 => next: Option<u64>,
    2 => pending: [i64; 2],
    3 => levels: u8,
    4 => fire: [bool; 2],
});

/// A CX22 or CX80 in native trackball mode.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Trackball(TrackballState);

impl Trackball {
    /// Attach at an absolute CPU-cycle tick.
    #[must_use]
    pub const fn new(now: u64) -> Self {
        Self(TrackballState {
            next: now.checked_add(32),
            pending: [0; 2],
            levels: 15,
            fire: [false; 2],
        })
    }

    /// Queue signed Q16 encoder steps after advancing earlier deadlines.
    /// Motion queued at a deadline is visible to that deadline's update.
    pub fn queue_motion(&mut self, now: u64, x_q16: i32, y_q16: i32) {
        if let Some(previous) = now.checked_sub(1) {
            self.advance_to(previous);
        }
        for (pending, delta) in self.0.pending.iter_mut().zip([x_q16, y_q16]) {
            *pending = pending.saturating_add(i64::from(delta));
        }
    }

    /// Apply encoder updates through the given absolute CPU-cycle tick.
    pub fn advance_to(&mut self, now: u64) {
        while let Some(tick) = self.0.next.filter(|&tick| tick <= now) {
            if self
                .0
                .pending
                .iter()
                .all(|d| d.unsigned_abs() < STEP.unsigned_abs())
            {
                let last = now - (now - tick) % 7;
                self.0.next = last.checked_add(7);
                break;
            }
            for (axis, pending) in self.0.pending.iter_mut().enumerate() {
                let step = (*pending / STEP).signum();
                if step != 0 {
                    *pending -= step * STEP;
                    let direction = 1 << (axis * 2);
                    self.0.levels = (self.0.levels & !direction) | (u8::from(step > 0) * direction);
                    self.0.levels ^= direction << 1;
                }
            }
            self.0.next = tick.checked_add(7);
        }
    }

    /// Set both fire contacts independently.
    pub fn set_fire(&mut self, left: bool, right: bool) {
        self.0.fire = [left, right];
    }

    #[must_use]
    pub const fn direction_levels(self) -> u8 {
        self.0.levels & 15
    }

    #[must_use]
    pub const fn trigger_level(self) -> bool {
        !self.0.fire[0] && !self.0.fire[1]
    }

    #[must_use]
    pub const fn next_deadline(self) -> Option<u64> {
        self.0.next
    }

    #[must_use]
    pub const fn state(self) -> TrackballState {
        self.0
    }

    #[must_use]
    pub const fn from_state(state: TrackballState) -> Self {
        Self(state)
    }
}
