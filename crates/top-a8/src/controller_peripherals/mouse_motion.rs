// SPDX-License-Identifier: MPL-2.0
//! Encoder scheduling shared by the ST and Amiga profiles (§2–3).

use top_state::pod_struct;

use super::{STEP, button_pot};
use crate::controller::PotDrive;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Axis {
    current: i64,
    target_q16: i64,
    next: Option<u64>,
}

pod_struct!(Axis {
    1 => current: i64,
    2 => target_q16: i64,
    3 => next: Option<u64>,
});

impl Axis {
    fn schedule(&mut self, now: u64) {
        let distance = self
            .current
            .saturating_mul(STEP)
            .saturating_sub(self.target_q16);
        if distance >> 16 == 0 {
            self.next = None;
        } else {
            let cycles = ((256 * STEP.unsigned_abs()) / distance.unsigned_abs()).clamp(1, 256);
            self.next = now.checked_add(cycles);
        }
    }

    fn advance_to(&mut self, now: u64) {
        let target = self.target_q16 >> 16;
        while let Some(tick) = self.next.filter(|&tick| tick <= now) {
            let step = target.cmp(&self.current);
            match step {
                core::cmp::Ordering::Less => self.current -= 1,
                core::cmp::Ordering::Greater => self.current += 1,
                core::cmp::Ordering::Equal => {
                    // With a fractional target, identical no-op deadlines may recur.
                    self.schedule(tick);
                    if let Some(next) = self.next {
                        let period = next - tick;
                        self.next = (now - (now - tick) % period).checked_add(period);
                    }
                    break;
                }
            }
            self.schedule(tick);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct MouseMotion {
    axes: [Axis; 2],
    left: bool,
    right: Option<bool>,
}

pod_struct!(MouseMotion {
    1 => axes: [Axis; 2],
    2 => left: bool,
    3 => right: Option<bool>,
});

impl MouseMotion {
    pub(super) fn queue_motion(&mut self, now: u64, x_q16: i32, y_q16: i32) {
        if let Some(previous) = now.checked_sub(1) {
            self.advance_to(previous);
        }
        for (axis, delta) in self.axes.iter_mut().zip([x_q16, y_q16]) {
            axis.target_q16 = axis.target_q16.saturating_add(i64::from(delta));
            if axis.next.is_none() {
                axis.schedule(now);
            }
        }
    }

    pub(super) fn advance_to(&mut self, now: u64) {
        for axis in &mut self.axes {
            axis.advance_to(now);
        }
    }

    pub(super) fn next_deadline(self) -> Option<u64> {
        self.axes.into_iter().filter_map(|axis| axis.next).min()
    }

    pub(super) const fn direction_levels(self, x: [u8; 4], y: [u8; 4]) -> u8 {
        // The indices are the low two bits of each signed encoder position.
        let phase_x = self.axes[0].current.to_le_bytes()[0] & 3;
        let phase_y = self.axes[1].current.to_le_bytes()[0] & 3;
        x[phase_x as usize] & y[phase_y as usize]
    }

    pub(super) fn set_left(&mut self, pressed: bool) {
        self.left = pressed;
    }

    pub(super) fn set_right(&mut self, pressed: bool) {
        if self.right.is_some() || pressed {
            self.right = Some(pressed);
        }
    }

    pub(super) const fn trigger_level(self) -> bool {
        !self.left
    }

    pub(super) const fn pot_drives(self) -> [PotDrive; 2] {
        let a = match self.right {
            None => PotDrive::Open,
            Some(pressed) => button_pot(pressed),
        };
        [a, PotDrive::Open]
    }
}
