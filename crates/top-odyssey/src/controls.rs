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
//!    BK12 prints the same vertical voltages beside other resistors, and with
//!    its delay parts they would put the picture 5 ms too low, so they are
//!    taken as left over from the BLAK drawing. Its knobs span the same
//!    places in the picture instead (U-4249).
//! 4. A wiper has the source resistance of its divider, and a capacitor
//!    hangs on it: 10 µF on HORIZ IN, 4.7 µF on VERT IN. A spot therefore
//!    follows its knob with a lag of up to about a tenth of a second. The
//!    cards that make player 2 glide add 100 µF and 47 µF.

use crate::derived::bk12;

/// A control between a resistor to the supply and one to ground, in ohms.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Divider {
    pub to_supply: u32,
    pub track: u32,
    pub to_ground: u32,
}

impl Divider {
    /// HORIZONTAL: R10, R6B, R12 (6500-9).
    pub const HORIZONTAL: Self = Self {
        to_supply: 15_000,
        track: 25_000,
        to_ground: 6_800,
    };

    /// VERTICAL: R7, R8, R9 (6500-9).
    pub const VERTICAL: Self = Self {
        to_supply: 18_000,
        track: 50_000,
        to_ground: 15_000,
    };

    /// CENTER: R15, R12, R11 on the master board (6500-9).
    pub const CENTER: Self = Self {
        to_supply: 47_000,
        track: 25_000,
        to_ground: 15_000,
    };

    /// ENGLISH: R4, R6A, R3 (6500-9). The flip-flop is the supply.
    pub const ENGLISH: Self = Self {
        to_supply: 10_000,
        track: 100_000,
        to_ground: 10_000,
    };

    /// Source resistance at the wiper. `position` is zero at the supply end
    /// of the track.
    #[must_use]
    pub fn wiper_ohms(self, position: u16) -> u64 {
        let used = u64::from(self.track) * u64::from(position) / u64::from(u16::MAX);
        let above = u64::from(self.to_supply) + used;
        let below = u64::from(self.to_ground) + u64::from(self.track) - used;
        above * below / (above + below).max(1)
    }

    /// Source resistance at the supply end of the track with the unused
    /// part bypassed: CENTER is a rheostat in the leg to ground.
    #[must_use]
    pub fn rheostat_ohms(self, position: u16) -> u64 {
        let used = u64::from(self.track) * u64::from(u16::MAX - position) / u64::from(u16::MAX);
        let above = u64::from(self.to_supply);
        let below = u64::from(self.to_ground) + used;
        above * below / (above + below).max(1)
    }
}

/// The resistors around the controls of one board and the voltages they
/// give. A pair holds the voltage at knob position 0 and at full travel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ControlCircuit {
    pub horizontal: Divider,
    pub vertical: Divider,
    pub center: Divider,
    pub english: Divider,
    /// HORIZ IN of the players, and of the wall for CENTER.
    pub horizontal_mv: (u16, u16),
    pub vertical_mv: (u16, u16),
    pub english_mv: (u16, u16),
    /// VERT IN of the wall generator. It places the short wall; the full
    /// one does not depend on it.
    pub wall_vertical_mv: u16,
}

impl ControlCircuit {
    /// Hand control 703488-2 and the BLAK board, with the printed voltages
    /// (6500-9).
    pub const BLAK: Self = Self {
        horizontal: Divider::HORIZONTAL,
        vertical: Divider::VERTICAL,
        center: Divider::CENTER,
        english: Divider::ENGLISH,
        horizontal_mv: (3_600, 1_800),
        vertical_mv: (4_000, 2_000),
        english_mv: (1_000, 4_800),
        wall_vertical_mv: 2_700,
    };

    /// Hand control 703488-3 and the BK12 board (6500-12, 6500-13).
    pub const BK12: Self = Self {
        horizontal: Divider {
            to_supply: 12_000,
            ..Divider::HORIZONTAL
        },
        vertical: Divider {
            to_supply: 15_000,
            ..Divider::VERTICAL
        },
        center: Divider {
            to_supply: 39_000,
            ..Divider::CENTER
        },
        english: Divider {
            to_ground: 4_700,
            ..Divider::ENGLISH
        },
        horizontal_mv: (bk12::LEFT_MV, bk12::RIGHT_MV),
        vertical_mv: (bk12::TOP_MV, bk12::BOTTOM_MV),
        english_mv: (bk12::ENGLISH_LOW_MV, bk12::ENGLISH_HIGH_MV),
        wall_vertical_mv: bk12::WALL_VERTICAL_MV,
    };
}

/// R10, from card pin 12 into the wall's position node, in ohms.
const WALL_SHIFT_OHMS: u64 = 39_000;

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
    pub fn horizontal_mv(self, circuit: &ControlCircuit) -> u16 {
        let (left, right) = circuit.horizontal_mv;
        knob_millivolts(self.horizontal, left, right)
    }

    /// Voltage sent to VERT IN of the player's spot generator.
    #[must_use]
    pub fn vertical_mv(self, circuit: &ControlCircuit) -> u16 {
        let (top, bottom) = circuit.vertical_mv;
        knob_millivolts(self.vertical, top, bottom)
    }

    /// Voltage of the open ENGLISH wiper while the English flip-flop powers
    /// it.
    #[must_use]
    pub fn english_mv(self, circuit: &ControlCircuit) -> u16 {
        let (low, high) = circuit.english_mv;
        knob_millivolts(self.english, low, high)
    }

    /// Source resistance of the ENGLISH wiper.
    #[must_use]
    pub fn english_ohms(self, circuit: &ControlCircuit) -> u64 {
        circuit.english.wiper_ohms(u16::MAX - self.english)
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
    /// (U-4242).
    #[must_use]
    pub fn wall_mv(self, circuit: &ControlCircuit) -> u16 {
        let (left, right) = circuit.horizontal_mv;
        knob_millivolts(self.center, left, right)
    }

    /// The same node with the supply on card pin 12. The extra resistor
    /// pulls the node up in proportion to its source resistance, so the
    /// wall stands further left for the same CENTER.
    #[must_use]
    pub fn shifted_wall_mv(self, supply_mv: u16, circuit: &ControlCircuit) -> u16 {
        let node = circuit.center.rheostat_ohms(self.center);
        let base = self.wall_mv(circuit);
        let pull = u64::from(supply_mv.saturating_sub(base)) * node / (node + WALL_SHIFT_OHMS);
        base.saturating_add(u16::try_from(pull).unwrap_or(u16::MAX))
    }
}

impl Default for ConsolePanel {
    fn default() -> Self {
        Self::CENTRED
    }
}

#[cfg(test)]
mod tests {
    use super::{ConsolePanel, ControlCircuit, Divider, PlayerUnit, knob_millivolts};

    #[test]
    fn source_resistances_follow_the_printed_dividers() {
        // 15 kΩ against 31.8 kΩ, and 40 kΩ against 6.8 kΩ.
        assert_eq!(Divider::HORIZONTAL.wiper_ohms(0), 10_192);
        assert_eq!(Divider::HORIZONTAL.wiper_ohms(u16::MAX), 5_811);
        // 47 kΩ against 40 kΩ, and against 15 kΩ.
        assert_eq!(Divider::CENTER.rheostat_ohms(0), 21_609);
        assert_eq!(Divider::CENTER.rheostat_ohms(u16::MAX), 11_370);
        // 60 kΩ on both sides of the ENGLISH wiper.
        let unit = PlayerUnit::CENTRED;
        assert_eq!(unit.english_ohms(&ControlCircuit::BLAK), 30_000);
        // The low end of BK12: 4.7 kΩ against 110 kΩ.
        let low = PlayerUnit { english: 0, ..unit };
        assert_eq!(low.english_ohms(&ControlCircuit::BK12), 4_507);
    }

    #[test]
    fn pin_12_moves_the_wall_to_the_left_everywhere() {
        let blak = &ControlCircuit::BLAK;
        for center in [0, u16::MAX / 2, u16::MAX] {
            let panel = ConsolePanel {
                center,
                ..ConsolePanel::CENTRED
            };
            assert!(panel.shifted_wall_mv(5_600, blak) > panel.wall_mv(blak) + 500);
        }
        // From the middle it lands at the left edge of the players' range.
        let middle = ConsolePanel::CENTRED.shifted_wall_mv(5_600, blak);
        assert!((3_500..=3_700).contains(&middle));
    }

    #[test]
    fn knob_ends_give_the_printed_voltages() {
        assert_eq!(knob_millivolts(0, 3_600, 1_800), 3_600);
        assert_eq!(knob_millivolts(u16::MAX, 3_600, 1_800), 1_800);
        assert_eq!(knob_millivolts(0, 1_000, 4_800), 1_000);
        assert_eq!(knob_millivolts(u16::MAX, 1_000, 4_800), 4_800);
        let unit = PlayerUnit::CENTRED;
        assert!((2_690..=2_710).contains(&unit.horizontal_mv(&ControlCircuit::BLAK)));
    }
}
