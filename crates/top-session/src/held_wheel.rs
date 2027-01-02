// SPDX-License-Identifier: MPL-2.0
//! How a held direction turns the Atari driving controller.
//!
//! The wheel has no rest position and no end, so a key or a pad button has to make
//! its steps. This is a choice of the host, not a fact of the hardware. A step at
//! each field turns a car of Indy 500 (16 steps) in about 0.27 s, which is too fast
//! to drive. Stella makes one step at once and then about one every four fields, and
//! so does this. The desktop and the MCP server use it for the 2600, and the desktop
//! for the 7800. It counts fields, never wall time, and no savestate holds it: a
//! movie records the steps.

/// Fields from one step to the next while a direction is held.
const FIELDS_PER_STEP: u8 = 4;

/// The direction held on one driving controller, and the fields since its last step.
/// A direction is 1 to the right, -1 to the left and 0 for none.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HeldWheel {
    direction: i16,
    fields: u8,
}

impl HeldWheel {
    /// The step of a direction that goes down between two fields. The same
    /// direction again makes none, and a release counts from the next field.
    pub fn press(&mut self, direction: i16) -> i16 {
        if direction == 0 || direction == self.direction {
            return 0;
        }
        *self = Self {
            direction,
            fields: 0,
        };
        direction
    }

    /// The step for the next field, with `direction` held in it.
    pub fn field(&mut self, direction: i16) -> i16 {
        if direction == 0 {
            *self = Self::default();
            return 0;
        }
        if direction != self.direction {
            return self.press(direction);
        }
        self.fields = (self.fields + 1) % FIELDS_PER_STEP;
        if self.fields == 0 { direction } else { 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    fn steps(wheel: &mut HeldWheel, held: &[i16]) -> Vec<i16> {
        held.iter()
            .map(|&direction| wheel.field(direction))
            .collect()
    }

    #[test]
    fn a_held_direction_steps_at_once_and_then_every_four_fields() {
        for way in [1, -1] {
            let mut wheel = HeldWheel::default();
            let want = [way, 0, 0, 0, way, 0, 0, 0, way];
            assert_eq!(steps(&mut wheel, &[way; 9]), want);
        }
    }

    #[test]
    fn a_new_press_and_a_change_of_direction_step_at_once() {
        let mut wheel = HeldWheel::default();
        assert_eq!(steps(&mut wheel, &[1, 1, 0, 1, 1]), [1, 0, 0, 1, 0]);
        let turned = steps(&mut wheel, &[-1, -1, -1, -1, -1]);
        assert_eq!(turned, [-1, 0, 0, 0, -1]);
    }

    #[test]
    fn two_presses_between_two_fields_make_one_step() {
        let mut wheel = HeldWheel::default();
        assert_eq!([1, 1, 0, 1].map(|way| wheel.press(way)), [1, 0, 0, 0]);
        assert_eq!(steps(&mut wheel, &[1; 4]), [0, 0, 0, 1]);
        assert_eq!(wheel.press(-1), -1);
    }
}
