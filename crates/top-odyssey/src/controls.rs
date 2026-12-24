// SPDX-License-Identifier: MPL-2.0
//! Player control units (703488) and the console panel.
//!
//! A player unit has a VERTICAL knob (R8, 50 kΩ), a HORIZONTAL knob (R6B,
//! 25 kΩ) with the ENGLISH knob (R6A, 100 kΩ) on the same shaft, and a
//! RESET push button, on a 12-pin cable (service manual 6500-4, 6500-9,
//! 6500-10). The console has CENTER (R12, 25 kΩ, wall position) and SPEED
//! (R3, 9 kΩ, ball speed) (6500-2, 6500-4).
//!
//! 1. A knob is an absolute position that stays where it was left, also
//!    while the console has no card: plan decision D9.
//! 2. The voltage ranges are the ones printed on the schematic: horizontal
//!    3.6 V to 1.8 V, vertical 4 V to 2 V, ENGLISH 1.0 V to 4.8 V. Voltage
//!    is taken as linear in the knob position; the taper of the controls
//!    and the loading of the wipers are part of U-4242.
//! 3. RESET is a three-pole switch. It releases the crowbar, grounds one
//!    input of the English flip-flop and grounds two card pins; what each
//!    contact does is in [`crate::board`] and [`crate::card`].

/// Linear interpolation of a voltage over the travel of a knob.
#[must_use]
pub fn knob_millivolts(position: u16, at_zero: u16, at_full: u16) -> u16 {
    let travel = u64::from(position);
    let full = u64::from(u16::MAX);
    let (low, high, up) = if at_zero <= at_full {
        (at_zero, at_full, travel)
    } else {
        (at_full, at_zero, full - travel)
    };
    let span = u64::from(high - low);
    low + u16::try_from(span * up / full).unwrap_or(high - low)
}

/// One player control unit. Positions run from 0 to 65,535.
#[derive(Clone, Copy, Debug, Eq, PartialEq, top_state::Pod)]
pub struct PlayerUnit {
    /// HORIZONTAL knob: 0 is the left edge of the picture.
    #[id(1)]
    pub horizontal: u16,
    /// VERTICAL knob: 0 is the top of the picture.
    #[id(2)]
    pub vertical: u16,
    /// ENGLISH knob: 0 is the low end of its voltage range.
    #[id(3)]
    pub english: u16,
    /// RESET button held.
    #[id(4)]
    pub reset: bool,
}

impl PlayerUnit {
    /// All three knobs at mid travel, RESET released.
    pub const CENTRED: Self = Self {
        horizontal: u16::MAX / 2,
        vertical: u16::MAX / 2,
        english: u16::MAX / 2,
        reset: false,
    };

    /// Voltage sent to HORIZ IN of the player's spot generator.
    #[must_use]
    pub fn horizontal_mv(self) -> u16 {
        knob_millivolts(self.horizontal, 3_600, 1_800)
    }

    /// Voltage sent to VERT IN of the player's spot generator.
    #[must_use]
    pub fn vertical_mv(self) -> u16 {
        knob_millivolts(self.vertical, 4_000, 2_000)
    }

    /// Voltage of the ENGLISH wiper while the English flip-flop powers it.
    #[must_use]
    pub fn english_mv(self) -> u16 {
        knob_millivolts(self.english, 1_000, 4_800)
    }
}

impl Default for PlayerUnit {
    fn default() -> Self {
        Self::CENTRED
    }
}

/// The two controls on the master control unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq, top_state::Pod)]
pub struct ConsolePanel {
    /// SPEED: 0 is the least series resistance, the fastest ball.
    #[id(1)]
    pub speed: u16,
    /// CENTER: horizontal position of the wall, 0 at the left.
    #[id(2)]
    pub center: u16,
}

impl ConsolePanel {
    /// Both controls at mid travel.
    pub const CENTRED: Self = Self {
        speed: u16::MAX / 2,
        center: u16::MAX / 2,
    };

    /// Voltage sent to HORIZ IN of the wall generator. The schematic prints
    /// 2.8 V at that node with the control centred; the range is taken to
    /// be the players' horizontal range until the divider is derived
    /// (U-4240, U-4242).
    #[must_use]
    pub fn wall_mv(self) -> u16 {
        knob_millivolts(self.center, 3_600, 1_800)
    }
}

impl Default for ConsolePanel {
    fn default() -> Self {
        Self::CENTRED
    }
}

#[cfg(test)]
mod tests {
    use super::{PlayerUnit, knob_millivolts};

    #[test]
    fn knob_ends_give_the_printed_voltages() {
        assert_eq!(knob_millivolts(0, 3_600, 1_800), 3_600);
        assert_eq!(knob_millivolts(u16::MAX, 3_600, 1_800), 1_800);
        assert_eq!(knob_millivolts(0, 1_000, 4_800), 1_000);
        assert_eq!(knob_millivolts(u16::MAX, 1_000, 4_800), 4_800);
        let unit = PlayerUnit::CENTRED;
        assert!((2_690..=2_710).contains(&unit.horizontal_mv()));
    }
}
